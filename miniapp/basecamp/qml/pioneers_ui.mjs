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
    // An app's proof (2026-12-26: 5,288,392 at base fees 8/8), as the core quotes it.
    proveNet: "5400000",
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

/// The helper this package ships in qml/bundled/ (0.7.0): the package build writes its SHA-256 here
/// (tools/bundle-helper.sh). The core checks the file against it before putting it in place.
export var BUNDLED_HELPER = { file: "pioneers", sha256: "@HELPER_SHA256@" }

/// The install job's args for this package's helper, or null when the package has none (a dev
/// tree where the build never wrote the checksum, or no file path for it).
export function bundledHelperArgs(path, sha256) {
    var p = String(path || "")
    var sha = String(sha256 || "").toLowerCase()
    if (p === "" || !/^[0-9a-f]{64}$/.test(sha)) return null
    return { path: p, sha256: sha }
}

/// Under the proving tools card (0.7.0).
export var PROVER_SHARED_NOTE =
    "About 70 MB, downloaded once for all your Logos apps."

export var PROVING_NOTE =
    "Proving runs on this computer for several minutes (about 8 minutes and ~7.5 GB RAM without a GPU)."

export var COST_SUMMARY_LINE =
    "A full run (move to private ~5.5M, claim ~6.3M, room proof ~4.6M, post ~1.45M) spends about 18M test LEZ. The Logos Pioneers faucet sends 25M once per account."

// ── Wallet choice at start-up (through Names Wallet SDK 1.1) ──────────────────

/**
 * Picks the start-up wallet from the SDK's `listWallets` probe result:
 * - If Names Wallet (`names`) answered `get_config` with SDK 1.x (`SDK.speaks`), use it.
 * - Otherwise fall back to the built-in wallet (`logos_pioneers_core`).
 */
// 0.4.4 (decided 2026-12-17, "Built-in by default"): Names Wallet 0.24.2 takes only generic private calls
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

// ── Your Pioneer, the item card (review 2026-12-17: "it has no balance or flow … it says pioneer 4x and 0001 5x") ──
// Laid out like the Names Wallet item page: a title, the privacy line, labelled facts, then what to do next.
// The number shows once (the title) and the name once (a labelled fact). Nothing under the picture: the art
// itself already says "Pioneer". The NFT copy on chain carries no number (every copy is the same picture);
// the number is your place in the room, so it exists only once you have entered. The private account's id
// is never shown here: the card sits beside your room entry, and a screenshot must not tie the two.
export var ITEM_PRIVATE_LINE = "Private · held by a private account of this wallet"
/// The LNS name fact once name hand-overs stopped (after entry #14, see PIONEER_NAMES_HANDED).
export var NAME_HANDOVERS_PAUSED = "Hand-overs paused"

function nextStepLine(step) {
    if (!step || typeof step !== "object") return ""
    var n = Math.floor(Number(step.number) || 0)
    var t = String(step.title || "")
    if (n < 1 || t === "") return ""
    return "Next: " + n + ". " + t + ", below."
}

/// One rule for every LEZ total this app shows (0.9): what the wallet can spend now (public +
/// private), then "plus N on its way" while change from a send is still pending. What a step
/// can afford still counts the pending part (canAffordClaim, proofFunding).
export function spendableLez(publicBal, privateBal) {
    return addDecimalStrings(normalizeDigits(publicBal), normalizeDigits(privateBal))
}

/// ", plus 3,510,565 on its way" while LEZ is pending, else "".
export function onItsWayTail(pendingPrivateBal) {
    var pending = normalizeDigits(pendingPrivateBal)
    return pending !== "0" ? ", plus " + formatCount(pending) + " on its way" : ""
}

/// "30,708,867 LEZ", or "30,708,867 LEZ, plus 3,510,565 on its way" (`unit`: the word after the
/// number, "LEZ" when not given).
export function lezTotalLine(publicBal, privateBal, pendingPrivateBal, unit) {
    var word = typeof unit === "string" && unit !== "" ? unit : "LEZ"
    return formatCount(spendableLez(publicBal, privateBal)) + " " + word + onItsWayTail(pendingPrivateBal)
}

function balanceFact(o) {
    if (o.publicBalance === undefined && o.privateBalance === undefined) return null
    if (o.balancesKnown === false) return { label: "Test LEZ", value: "…" }
    return { label: "Test LEZ", value: lezTotalLine(o.publicBalance, o.privateBalance, o.pendingPrivate) }
}

export function pioneerItemView(o) {
    o = o || {}
    var num = Math.floor(Number(o.number) || 0)
    var entered = o.entered === true && num > 0
    var holds = o.holds === true || entered
    var firstLine = Math.floor(Number(o.firstLine) || 111)
    var facts = []
    var bal = balanceFact(o)
    if (!holds) {
        facts.push({ label: "Supply", value: "11,111, free" })
        facts.push({ label: "Claimed into", value: "A private account" })
        facts.push({ label: "The room", value: "1,111 entries" })
        if (bal) facts.push(bal)
        // Built-in wallet before its first sync: it may hold a Pioneer already, so don't say it doesn't.
        if (o.balancesKnown === false) return { title: "Checking your wallet…", privacy: "", facts: facts, next: "", entered: false }
        return { title: "Not claimed yet", privacy: "", facts: facts,
                 next: o.soldOut === true ? "" : nextStepLine(o.nextStep), entered: false }
    }
    if (!entered) {
        facts.push({ label: "Number", value: "Your place in the room" })
        facts.push({ label: "LNS name", value: NAME_HANDOVERS_PAUSED })
        if (bal) facts.push(bal)
        return { title: "Not numbered yet", privacy: ITEM_PRIVATE_LINE, facts: facts,
                 next: o.roomFull === true ? ROOM_FULL_LINE : nextStepLine(o.nextStep), entered: false }
    }
    // Only entrants #1 to #14 were handed their name; later entrants see that hand-overs are paused.
    var held = pioneerNameHeld(num)
    facts.push({ label: "LNS name", value: held !== "" ? held : NAME_HANDOVERS_PAUSED })
    facts.push({ label: "Place", value: num <= firstLine ? "One of the first " + firstLine : "After the first " + firstLine })
    var blk = Math.floor(Number(o.blockId) || 0)
    var date = String(o.date || "").trim()
    var when = (blk > 0 ? "Block " + formatCount(blk) : "") + (blk > 0 && date !== "" ? " · " : "") + date
    if (when !== "") facts.push({ label: "Entered", value: when })
    var note = String(o.message || "").trim()
    if (note !== "") facts.push({ label: "Note", value: "“" + note + "”" })
    if (bal) facts.push(bal)
    return { title: formatEntryNumber(num), privacy: ITEM_PRIVATE_LINE, facts: facts, next: "", entered: true }
}

// ── Share on X (decided 2026-12-17): a copy box with a link to the Pioneers page ──
// The claim puts the NFT in a private account, so a claimed-only post names no account and no number
// (the number exists only once you enter the room). A name is used only if it is a valid LNS label.
export var SHARE_URL = "https://nameswallet.app/pioneers/"
export var X_URL_LENGTH = 23   // X counts every link as 23 characters

export function shareText(opts) {
    var o = opts || {}
    var num = Math.floor(Number(o.number) || 0)
    // No entry number and no name in the post (decided 2026-12-17): both point to the app wallet's room account, so
    // posting them would tie the X account to that wallet.
    if (o.entered === true && num > 0) {
        return "I'm a Logos Pioneer: I entered the Logos Pioneers room on the Logos testnet. Posting order is bragging order.\n\n" + SHARE_URL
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

// Name hand-overs stopped after entry #14 (the Pioneers page says the same).
export var PIONEER_NAMES_HANDED = 14
export var PIONEER_NAME_BEFORE_LINE =
    "Entrants #1 to #14 hold the permanent LNS name for their number (pioneer0001 to pioneer0014). " +
    "Name hand-overs for later entrants are paused, so for now the name may not reach your wallet."

export function pioneerName(number) {
    var n = Number(number)
    // Entry numbers #1 to #1111 map to pioneerNNNN (four digits, as the room numbers #0001). Only #1 to #14
    // were handed their name; later hand-overs are paused (PIONEER_NAME_BEFORE_LINE).
    if (!isFinite(n) || Math.floor(n) !== n || n < 1 || n > Codec.DEFAULT_ROOM_CAP) return ""
    var s = String(n)
    while (s.length < 4) s = "0" + s
    return "pioneer" + s
}

// The name an entrant was actually handed: pioneerNNNN for #1 to #14, "" for everyone else.
export function pioneerNameHeld(number) {
    var n = Number(number)
    return n <= PIONEER_NAMES_HANDED ? pioneerName(n) : ""
}

// The number the next entrant would get. No name: hand-overs are paused (PIONEER_NAME_BEFORE_LINE).
export function pioneerNextLine(roomOpen, countKnown, roomTotal) {
    if (roomOpen !== true || countKnown !== true) return ""
    var total = Number(roomTotal)
    if (!isFinite(total) || Math.floor(total) !== total || total < 0) return ""
    var nextNum = total + 1
    if (pioneerName(nextNum) === "") return ""
    return "You would be #" + nextNum + "."
}

export function pioneerBeforeEnterText(roomOpen, countKnown, roomTotal) {
    var next = pioneerNextLine(roomOpen, countKnown, roomTotal)
    return next !== "" ? (PIONEER_NAME_BEFORE_LINE + " " + next) : PIONEER_NAME_BEFORE_LINE
}

// No name promise here: hand-overs are paused, and #1 to #14 already hold theirs.
export function pioneerAfterEnterLine(number) {
    var n = Math.floor(Number(number) || 0)
    return n > 0 ? ("You entered the room. You are Pioneer #" + n + ".") : "You entered the room."
}

// An entry's name in the room list: the pioneer name only where it was handed over (#1 to #14),
// otherwise the account's own LNS name, otherwise the short account.
export function formatEntryActor(account, nameCache, entryNumber) {
    var pName = pioneerNameHeld(entryNumber)
    if (pName !== "") return pName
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
    var actor = formatEntryActor(entry.account, nameCache, entry.number)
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
        if (o.roomFull === true || o.entryOnItsWay === true) {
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

/// An entry sent before the app was closed (0.7.2).
export const ENTRY_ON_ITS_WAY_LINE = "Your room entry was sent and is on its way. This page updates when it arrives. You don't need to do or pay anything."

export function enterPrereqLine(opts) {
    var o = opts || {}
    if (!o.deployed || o.entered === true) return ""
    if (o.roomFull === true) {
        var cap = Number(o.roomCap || Codec.DEFAULT_ROOM_CAP)
        return "The room is full (all " + formatCount(cap) + " entries are taken)."
    }
    if (o.entryOnItsWay === true) return ENTRY_ON_ITS_WAY_LINE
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

export function formatPostedEntry(entry, fallbackNumber, fallbackMessage, fallbackDate, fallbackBlockId, nameCache, activeAccount) {
    var num = entry && entry.number ? Number(entry.number) : Number(fallbackNumber || 0)
    var msg = entry && entry.message !== undefined ? String(entry.message) : String(fallbackMessage || "")
    var date = entry && entry.date ? String(entry.date) : String(fallbackDate || "")
    var blk = entry && entry.blockId ? Number(entry.blockId) : Number(fallbackBlockId || 0)
    var acct = entry && entry.account ? String(entry.account) : String(activeAccount || "")
    var pName = pioneerNameHeld(num)
    var displayActor = formatEntryActor(acct, nameCache, num)
    return {
        number: num,
        accessGranted: ACCESS_GRANTED_TAG,
        headline: pioneerAfterEnterLine(num),
        pioneerName: pName,
        displayActor: displayActor,
        message: msg,
        date: date,
        blockId: blk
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

/// The proof landed, but this app never got the slot the room entry needs (it landed after the
/// helper stopped waiting).
export var PROOF_WITHOUT_SLOT_LINE = "The proof step took too long to reach a block, so it can't be used to enter the room. Your Pioneer is safe. Press Try again to make a new proof."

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
                ? (ACCESS_GRANTED_TAG + " — " + pioneerAfterEnterLine(num))
                : (ACCESS_GRANTED_TAG + " — You entered the room.")
        }
        if (cs === "rejected") return "You declined entering the room. Nothing was sent."
        if (cs === "cancelled") return "You withdrew the room entry. Nothing was sent."
        if (cs === "failed") {
            var cerr = String(callReq.error || "")
            if (cerr.indexOf("room: full") >= 0) return ROOM_FULL_LINE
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
            return feeShortWords((proofReq.status && proofReq.status.plain_message) || proofReq.error || "Could not prove membership.")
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

export function claimApprovalSummary() {
    return {
        whatBecomesPublic: [
            "One Logos Pioneers NFT is minted (supply counter increases by 1)",
            "Your public account moves test LEZ into your private account if needed for fees"
        ],
        whatStaysPrivate: [
            "Your private account ID does not appear in the claim transaction",
            "Your NFT holding is stored privately"
        ],
        keepOpenNote: "Keep Basecamp open until it finishes."
    }
}

export function proofApprovalSummary(publicAccount, message) {
    var pub = stripAccountPrefix(publicAccount)
    var msg = String(message || "")
    var becomes = [
        "Your room account: " + (pub || "(public account)"),
        msg !== "" ? ('Your room note: "' + msg + '"') : "Your room note: (none)",
        "A proof slot on chain (not linked to your private account)"
    ]
    return {
        whatBecomesPublic: becomes,
        whatStaysPrivate: [
            "Which Logos Pioneers NFT you hold",
            "Which private account holds it",
            "Your private balance"
        ],
        provingNote: PROVING_NOTE,
        keepOpenNote: "Keep Basecamp open until it finishes."
    }
}

// ── Step-by-step path and live checklist parts (B14) ─────────────────────────

export var CLAIM_DONE_LINE = "You hold a Logos Pioneer, in your private account."
export var ROOM_CLOSED_SHORT_LINE = "The room opens soon."

export function claimNeedsShield(privateBal, pendingPrivateBal) {
    var priv = addDecimalStrings(privateBal, pendingPrivateBal || "0")
    return compareDecimalStrings(priv, COST_ESTIMATE.claimOnHand) < 0
}

/**
 * Pure step state machine for the 4-step Logos Pioneers path:
 *   1 Get test LEZ · 2 Claim your Pioneer · 3 Enter the room · 4 Share on X (optional)
 * Returns `{ current, steps: [{ id, number, title, state: "done"|"now"|"later"|"optional", line }] }`;
 * `current` is "done" when no required step is left (step 4 is never "now").
 */
export function pioneerSteps(state) {
    var s = state || {}
    var pubBal = normalizeDigits(s.publicBalance)
    var privBal = normalizeDigits(s.privateBalance)
    var pendPriv = normalizeDigits(s.pendingPrivateBalance)
    var totalBal = addDecimalStrings(pubBal, addDecimalStrings(privBal, pendPriv))
    var holds = s.holdsNft === true
    var entered = s.roomEntered === true
    var roomOpen = s.roomOpen === true
    var roomFull = s.roomFull === true
    var faucetClaimed = s.faucetClaimed === true
    var canClaim = canAffordClaim(pubBal, privBal, pendPriv)
    var faucetAmt = normalizeDigits(s.faucetClaimedAmount || COST_ESTIMATE.faucetAmount)
    if (faucetAmt === "0") faucetAmt = COST_ESTIMATE.faucetAmount

    var step1Done = faucetClaimed || canClaim || holds || entered
    var step2Done = holds || entered
    var step3Done = entered

    // Steps 1-3 are the required path. Step 4 (Share on X) is optional: never the step to do
    // now; copying the post completes it (nothing can check X). "done" = nothing required left.
    var postCopied = s.postCopied === true
    var current = "faucet"
    if (!step1Done) {
        current = "faucet"
    } else if (!step2Done) {
        current = "claim"
    } else if (roomOpen && !step3Done) {
        current = "enter"
    } else {
        current = "done"
    }

    var step1State = step1Done ? "done" : "now"
    var step1Line = ""
    if (step1Done) {
        if (faucetClaimed) {
            if (!canClaim && !holds && !entered && totalBal === "0") {
                step1Line = formatCount(faucetAmt) + " test LEZ requested (arriving soon)"
            } else {
                step1Line = formatCount(faucetAmt) + " test LEZ received"
            }
        } else if (canClaim) {
            step1Line = formatCount(spendableLez(pubBal, privBal)) + " test LEZ ready" + onItsWayTail(pendPriv)
        } else {
            step1Line = "Test LEZ ready"
        }
    } else {
        step1Line = "Claim 25,000,000 test LEZ from the faucet"
    }

    var step2State = step2Done ? "done" : (current === "claim" ? "now" : "later")
    var step2Line = ""
    if (step2Done) {
        step2Line = CLAIM_DONE_LINE
    } else if (step2State === "now") {
        step2Line = s.claimBusy === true ? "Claiming your Pioneer…" : "Move funds, make the claim proof, and send"
    } else {
        step2Line = "after you get test LEZ"
    }

    var step3State = step3Done ? "done" : (current === "enter" ? "now" : "later")
    var step3Line = ""
    if (step3Done) {
        var eNum = Number(s.entryNumber || 0)
        var pName = pioneerNameHeld(eNum)
        if (pName !== "") {
            step3Line = pioneerAfterEnterLine(eNum)
        } else {
            var eActor = String(s.entryActor || "").trim()
            var eMsg = String(s.entryMessage || "").trim()
            var pieces = []
            pieces.push(eNum > 0 ? ("Pioneer #" + eNum) : "Entered the room")
            if (eActor !== "") pieces.push(eActor)
            if (eMsg !== "") pieces.push('"' + eMsg + '"')
            step3Line = pieces.join(" · ")
        }
    } else if (!roomOpen) {
        step3Line = ROOM_CLOSED_SHORT_LINE
    } else if (step3State === "now") {
        step3Line = roomFull ? "The room is full" : (s.enterBusy === true ? "Entering the room…" : "Prove privately and post your entry")
    } else {
        step3Line = "after you claim"
    }

    var step4State = postCopied ? "done" : (current === "done" ? "optional" : "later")
    var step4Line = ""
    if (step4State === "done") {
        step4Line = "Post copied"
    } else if (step4State === "optional") {
        step4Line = "Copy a post for X"
    } else if (!step2Done) {
        step4Line = "after you claim"
    } else {
        step4Line = "after you enter the room"
    }

    return {
        current: current,
        steps: [
            { id: "faucet", number: 1, title: "Get test LEZ", state: step1State, line: step1Line },
            { id: "claim", number: 2, title: "Claim your Pioneer", state: step2State, line: step2Line },
            { id: "enter", number: 3, title: "Enter the room", state: step3State, line: step3Line },
            { id: "share", number: 4, title: "Share on X (optional)", state: step4State, line: step4Line }
        ]
    }
}

function normalizeClaimPhase(raw) {
    var p = String(raw || "").toLowerCase()
    if (p === "shield" || p === "shielding" || p === "plan" || p === "simulate" || p === "checking") return "shield"
    if (p === "prove" || p === "proving") return "prove"
    if (p === "claim" || p === "submit" || p === "confirm" || p === "waiting" || p === "waiting-for-block" || p === "sent") return "confirm"
    if (p === "done") return "done"
    return ""
}

function readElapsedSeconds(obj) {
    if (!obj || typeof obj !== "object") return null
    if (typeof obj.elapsedSeconds === "number" && obj.elapsedSeconds >= 0) return obj.elapsedSeconds
    if (typeof obj.elapsed_seconds === "number" && obj.elapsed_seconds >= 0) return obj.elapsed_seconds
    if (obj.status && typeof obj.status.elapsed_seconds === "number" && obj.status.elapsed_seconds >= 0) {
        return obj.status.elapsed_seconds
    }
    return null
}

/**
 * Maps a claim SDK request / job record onto the 3 visible claim checklist parts:
 *   a. shield  b. prove  c. confirm
 * Returns `[{ id, title, state: "waiting"|"running"|"done"|"failed", elapsed, line }]`.
 */
export function claimParts(req) {
    var r = req && typeof req === "object" ? req : null
    var shieldNotNeeded = false
    if (r) {
        if (r.needShield === false || r.shieldSkipped === true || r.shield_skipped === true) {
            shieldNotNeeded = true
        }
    }
    var parts = [
        {
            id: "shield",
            title: "Move test LEZ into your private account (about 4 minutes)",
            state: shieldNotNeeded ? "done" : "waiting",
            elapsed: "",
            line: shieldNotNeeded ? "done · not needed" : ""
        },
        {
            id: "prove",
            title: "Make the claim proof on this computer (about 7 minutes, ~7.5 GB memory)",
            state: "waiting",
            elapsed: "",
            line: ""
        },
        {
            id: "confirm",
            title: "Send the claim and wait for a block (about 1 minute)",
            state: "waiting",
            elapsed: "",
            line: ""
        }
    ]

    if (!r) return parts
    var st = String(r.state || "").toLowerCase()
    var rawPhase = String(r.phase || r.step || "").toLowerCase()
    if (st === "" || st === "idle") return parts

    var doneA = shieldNotNeeded ? "done · not needed" : "done"

    if (st === "done" || rawPhase === "done") {
        parts[0].state = "done"; parts[0].line = doneA
        parts[1].state = "done"; parts[1].line = "done"
        parts[2].state = "done"; parts[2].line = "done"
        return parts
    }

    var secs = readElapsedSeconds(r)
    var elapsedStr = secs !== null ? formatElapsed(secs) : ""

    if (st === "failed" || st === "rejected" || st === "cancelled" || st === "expired") {
        var errLine = claimStatusLine(r, false) || String(r.error || "Could not claim your Logos Pioneer.")
        var fp = normalizeClaimPhase(r.failedPhase || r.phase || r.step)
        if (fp === "shield" && shieldNotNeeded) fp = "prove"
        if (fp === "" || fp === "done") fp = shieldNotNeeded ? "prove" : "shield"
        var failIdx = fp === "shield" ? 0 : (fp === "prove" ? 1 : 2)
        for (var fi = 0; fi < 3; fi++) {
            if (fi < failIdx) {
                parts[fi].state = "done"
                parts[fi].line = fi === 0 ? doneA : "done"
            } else if (fi === failIdx) {
                parts[fi].state = "failed"
                parts[fi].line = errLine
            } else {
                parts[fi].state = "waiting"
                parts[fi].line = "waiting"
            }
        }
        return parts
    }

    // Running / pending / sent
    var active = ""
    if (st === "sent" || st === "not_seen_yet") {
        if (normalizeClaimPhase(rawPhase) === "shield" && !shieldNotNeeded) {
            active = "shield"
        } else {
            active = "confirm"
        }
    } else {
        active = normalizeClaimPhase(rawPhase)
        if (active === "shield" && shieldNotNeeded) active = "prove"
        if (active === "" || active === "done") active = shieldNotNeeded ? "prove" : "shield"
    }

    var activeIdx = active === "shield" ? 0 : (active === "prove" ? 1 : 2)
    for (var i = 0; i < 3; i++) {
        if (i < activeIdx) {
            parts[i].state = "done"
            parts[i].line = i === 0 ? doneA : "done"
        } else if (i === activeIdx) {
            parts[i].state = "running"
            parts[i].elapsed = elapsedStr
            parts[i].line = (st === "sent" || st === "not_seen_yet")
                ? ("waiting for a block" + (elapsedStr !== "" ? (" · " + elapsedStr) : ""))
                : ("running" + (elapsedStr !== "" ? (" · " + elapsedStr) : ""))
        } else {
            parts[i].state = "waiting"
            parts[i].line = "waiting"
        }
    }
    return parts
}

/**
 * Maps an enter-room request (either `{ proofReq, callReq, elapsedSeconds }` or a single
 * proof/call/job request object) onto the 3 visible enter checklist parts:
 *   a. prove  b. post  c. confirm
 * Returns `[{ id, title, state: "waiting"|"running"|"done"|"failed", elapsed, line }]`.
 */
export function enterParts(req) {
    var parts = [
        {
            id: "prove",
            title: "Make your room proof on this computer (about 8 minutes, ~7.5 GB memory)",
            state: "waiting",
            elapsed: "",
            line: ""
        },
        {
            id: "post",
            title: "Post your entry to the room",
            state: "waiting",
            elapsed: "",
            line: ""
        },
        {
            id: "confirm",
            title: "Wait for a block (about 1 minute)",
            state: "waiting",
            elapsed: "",
            line: ""
        }
    ]
    if (!req || typeof req !== "object") return parts

    var hasPair = Object.prototype.hasOwnProperty.call(req, "proofReq") || Object.prototype.hasOwnProperty.call(req, "callReq")
    var proofReq = hasPair ? (req.proofReq || null) : null
    var callReq = hasPair ? (req.callReq || null) : null
    var single = hasPair ? null : req

    var secs = readElapsedSeconds(req)
    if (secs === null && proofReq) secs = readElapsedSeconds(proofReq)
    if (secs === null && callReq) secs = readElapsedSeconds(callReq)
    var elapsedStr = secs !== null ? formatElapsed(secs) : ""

    function setActive(activeIdx, runLabel) {
        for (var i = 0; i < 3; i++) {
            if (i < activeIdx) {
                parts[i].state = "done"
                parts[i].line = "done"
            } else if (i === activeIdx) {
                parts[i].state = "running"
                parts[i].elapsed = elapsedStr
                parts[i].line = (runLabel || "running") + (elapsedStr !== "" ? (" · " + elapsedStr) : "")
            } else {
                parts[i].state = "waiting"
                parts[i].line = "waiting"
            }
        }
    }

    function setFailed(failIdx, errMsg) {
        for (var i = 0; i < 3; i++) {
            if (i < failIdx) {
                parts[i].state = "done"
                parts[i].line = "done"
            } else if (i === failIdx) {
                parts[i].state = "failed"
                parts[i].line = errMsg
            } else {
                parts[i].state = "waiting"
                parts[i].line = "waiting"
            }
        }
    }

    if (callReq) {
        var cs = String(callReq.state || "").toLowerCase()
        var cp = String(callReq.phase || callReq.step || "").toLowerCase()
        if (cs === "done" || cp === "done") {
            parts[0].state = "done"; parts[0].line = "done"
            parts[1].state = "done"; parts[1].line = "done"
            parts[2].state = "done"; parts[2].line = "done"
            return parts
        }
        if (cs === "failed" || cs === "rejected" || cs === "cancelled" || cs === "expired") {
            var cerr = enterStatusLine(null, callReq, false) || String(callReq.error || "Could not enter the room.")
            setFailed((cp === "confirm" || cp === "waiting-for-block") ? 2 : 1, cerr)
            return parts
        }
        if (cs === "sent" || cs === "not_seen_yet" || cp === "confirm" || cp === "waiting-for-block" || cp === "waiting") {
            setActive(2, "waiting for a block")
            return parts
        }
        if (cs === "running" || cs === "pending") {
            setActive(1, "running")
            return parts
        }
    }

    if (proofReq) {
        var pst = proofReq.status && proofReq.status.state
            ? String(proofReq.status.state).toLowerCase()
            : String(proofReq.state || "").toLowerCase()
        if (pst === "ready" || pst === "done") {
            setActive(1, "running")
            return parts
        }
        if (pst === "failed" || pst === "rejected" || pst === "cancelled" || pst === "expired") {
            var perr = enterStatusLine(proofReq, null, false) || "Could not prove membership."
            setFailed(0, perr)
            return parts
        }
        if (pst !== "" && pst !== "idle") {
            var lbl = (pst === "waiting-for-block" || pst === "sent") ? "waiting for proof block" : "running"
            setActive(0, lbl)
            return parts
        }
    }

    if (single) {
        var ss = single.status && single.status.state
            ? String(single.status.state).toLowerCase()
            : String(single.state || "").toLowerCase()
        var sp = String(single.phase || single.step || "").toLowerCase()
        if (ss === "" || ss === "idle") return parts
        if (ss === "done" || sp === "done") {
            parts[0].state = "done"; parts[0].line = "done"
            parts[1].state = "done"; parts[1].line = "done"
            parts[2].state = "done"; parts[2].line = "done"
            return parts
        }
        if (ss === "failed" || ss === "rejected" || ss === "cancelled" || ss === "expired") {
            var serr = enterStatusLine(single, single.error ? single : null, false) || String(single.error || "Could not enter the room.")
            var sFail = (sp === "confirm" || sp === "waiting-for-block") ? 2 : ((sp === "post" || sp === "entering" || sp === "submit") ? 1 : 0)
            setFailed(sFail, serr)
            return parts
        }
        if (ss === "sent" || ss === "not_seen_yet" || sp === "confirm" || sp === "waiting-for-block" || sp === "waiting") {
            setActive(2, "waiting for a block")
            return parts
        }
        if (ss === "ready" || sp === "post" || sp === "entering" || sp === "submit") {
            setActive(1, "running")
            return parts
        }
        setActive(0, "running")
        return parts
    }

    return parts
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

export function buildMembershipProofRequest(cfg, publicAccount, message) {
    var onchain = {
        consumer: (cfg && cfg.roomProgram) || "",
        actor: stripAccountPrefix(publicAccount),
        submission_id: (cfg && cfg.submissionId) || "",
        message: String(message || "")
    }
    return {
        program: (cfg && cfg.nftProgram) || "",
        collection: (cfg && cfg.pioneersCollection) || "",
        purpose: "Enter the Logos Pioneers room",
        onchain: onchain,
        ttl: 3600000
    }
}

export function buildRoomEnterCall(cfg, slotHex, message) {
    var actBytes = Codec.encodeRoomAct(slotHex, message, "")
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
                inflight[target] = false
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

/// The room after a read that missed some entries (`unread`): entries never change once written,
/// so the ones already on screen stay.
export function keepUnreadEntries(shown, entries, unread) {
    var out = (entries || []).slice()
    var missing = unread || []
    var old = shown || []
    for (var i = 0; i < old.length; i++) {
        if (missing.indexOf(old[i].number) >= 0) out.push(old[i])
    }
    out.sort(function(a, b) { return a.number - b.number })
    return out
}

/// The room log's line when some entries failed to load ("" when none did).
export function roomUnreadLine(count) {
    var n = Math.max(0, Math.floor(Number(count) || 0))
    if (n === 0) return ""
    return n + (n === 1 ? " entry" : " entries") + " could not be read. Refresh to try again."
}

/// Once failed reads of room entries, with no good one between them, have taken this long, the
/// network has stopped answering: the rest count as unread instead of each waiting to time out.
export var ROOM_FAILED_READS_LIMIT_MS = 45000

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
        // Entry numbers to read; the ones whose read failed get one more try after the rest.
        var queue = []
        for (var q = 1; q <= total; q++) queue.push(q)
        var at = 0
        var failed = []
        var retried = false
        var pumping = false
        var failedMs = 0

        function finish() {
            entries.sort(function(a, b) { return a.number - b.number })
            onDone({
                ok: true,
                initialized: true,
                total: total,
                cap: cap,
                firstLine: firstLine,
                full: total >= cap,
                entries: entries,
                unread: failed.concat(queue.slice(at)),
                error: ""
            })
        }

        function pump() {
            if (pumping) return
            pumping = true
            while (failedMs < ROOM_FAILED_READS_LIMIT_MS && (at < queue.length || (failed.length > 0 && !retried))) {
                if (at >= queue.length) {
                    queue = failed
                    failed = []
                    at = 0
                    retried = true
                }
                var n = queue[at]
                var askedMs = Date.now()
                at += 1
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
                    handleEntry(n, askedMs, errE, accE)
                    pump()
                })
                if (!syncDone) {
                    pumping = false
                    return
                }
                handleEntry(n, askedMs, syncErr, syncAcc)
            }
            pumping = false
            finish()
        }

        function handleEntry(n, askedMs, errE, accE) {
            if (errE) {
                failed.push(n)
                failedMs += Date.now() - askedMs
                return
            }
            failedMs = 0
            if (accE) {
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
                } else {
                    failed.push(n)
                }
            }
        }

        pump()
    })
}

// ── Built-in wallet sync (core 0.3.2: `status` answers at once from the last known status) ──

/// How old the built-in wallet's numbers are, from core `status().sync`. `known`: a status was
/// read at least once (otherwise balances and holdings are unknown, not zero); `fresh`: read after
/// this wallet's last transaction (otherwise "not held" may just be old); `running`: a sync runs.
export function coreSyncView(st) {
    var s = (st && st.sync && typeof st.sync === "object") ? st.sync : null
    if (!s) return { known: true, fresh: true, running: false, seconds: 0, busy: false, error: "" }
    // A new install before the proving tools: no wallet exists yet, so there is nothing to check
    // (balances are zero). Without this the card says "Checking your wallet…" until the tools are in.
    var noWalletYet = st.wallet_ready === false && s.running !== true
        && !!st.prover && st.prover.helper_installed === false
    if (noWalletYet) return { known: true, fresh: true, running: false, seconds: 0, busy: false, error: "" }
    return {
        known: s.known === true,
        fresh: s.fresh === true,
        running: s.running === true,
        seconds: Math.max(0, Math.floor(Number(s.elapsed_seconds) || 0)),
        busy: s.wallet_busy === true,
        error: s.error ? String(s.error) : "",
        // When the last sync ended, failed or not (0: an older core doesn't say).
        finishedMs: Number(s.finished_ms) || 0
    }
}

/// A yes/no (holds a Pioneer, entered the room) from a status that may be old: nothing known
/// keeps what the screen has; a fresh status decides; an older one can only add a yes.
export function mergeStatusFlag(current, fromStatus, view) {
    if (!view || !view.known) return current === true
    if (view.fresh) return fromStatus === true
    return current === true || fromStatus === true
}

/// The address line of the "Your wallet" card. "Creating wallet…" only while the wallet is
/// really being made (the core answered, has the helper, and has no accounts yet).
export function walletAddressLine(o) {
    var acct = String((o && o.account) || "")
    if (acct !== "") return acct
    if (o && o.namesWallet) return "Connect Names Wallet to see your address."
    if (!o || !o.answered) return "Reading your wallet…"
    if (o.error) return "Couldn't make your wallet: " + o.error
    if (!o.helperInstalled) return "No wallet yet. It is made once the proving tools are installed."
    return "Creating wallet…"
}

// What a failed connection looks like in the core's and the helper's own errors.
var NET_WORDS = /Network Error|https?:\/\/\S+: |Unexpected EOF|connection (closed|refused|reset)|Dns Failed|timed out reading|Could not reach the (sequencer|network)/i

/// The wallet's own file can't be read (damaged, or its password file is): not the network's fault,
/// and never with the path (0.10.8).
export var WALLET_FILE_LINE = "This wallet's file can't be read, so nothing can be claimed or sent. Nothing was changed. Restart Basecamp; if it stays, keep the wallet's files and put a backup back."
var WALLET_FILE_WORDS = /Failed to load storage/i

/// An error for the person (0.10.6): addresses and the network's own error are left out, the rest
/// is said as it was.
export function plainError(text) {
    var said = String(text || "")
    if (WALLET_FILE_WORDS.test(said)) return WALLET_FILE_LINE
    if (/^Invalid JSON from sequencer/.test(said)) return "The network gave an answer that can't be read. Try again in a minute."
    if (!NET_WORDS.test(said)) return said
    // Brackets with one pair inside: "(… (connection closed))".
    said = said.replace(/\s*\((?:[^()]|\([^()]*\))*\)/g, function(m) { return NET_WORDS.test(m) ? "" : m })
    return said.replace(/Could not reach the sequencer: .*$/, "Can't reach the network just now. Check your connection and try again.")
}

/// One answer with its error made plain. The full words stay in `error_detail`.
export function plainAnswer(res) {
    if (!res || typeof res !== "object" || typeof res.error !== "string") return res
    var plain = plainError(res.error)
    if (plain !== res.error) { res.error_detail = res.error; res.error = plain }
    return res
}

/// The sync line under the address (empty when the numbers are current).
export function walletSyncLine(view) {
    if (!view) return ""
    if (view.running) return "Syncing with the testnet… " + formatElapsed(view.seconds)
    if (view.error && NET_WORDS.test(view.error)) return "Can't reach the testnet just now. Trying again shortly."
    if (view.error && WALLET_FILE_WORDS.test(view.error)) return WALLET_FILE_LINE
    if (view.error) return "Couldn't sync with the testnet (" + view.error + "). Trying again shortly."
    if (view.busy) return "Balances update when the current transaction finishes."
    if (view.known && !view.fresh) return "Updating after your transaction…"
    return ""
}

/// The room log's line when it shows no entries. "Standing by" only when the core says the room
/// is not deployed; before the first read it says so instead of looking empty.
export function roomEmptyLine(o) {
    if (o && o.deployedKnown && !o.deployed) return "> STANDING BY — ROOM LOG APPEARS ONCE DEPLOYED."
    if (!o || !o.loaded) return "> READING THE ROOM…"
    if (Number(o.total) > 0) return "> THE ENTRIES COULD NOT BE READ. REFRESH TO TRY AGAIN."
    return "> NO ENTRIES YET. BE #0001."
}

/// How long the app keeps checking for a transaction's result before it says so and stops.
export var TX_WATCH_LIMIT_MS = 10 * 60 * 1000
export var TX_WATCH_GAVE_UP_LINE = "This hasn't shown up in your wallet after 10 minutes. It may still arrive: reopen the app to check again."

/// What a wallet shows, for `txLanded`: `{publicBalance, privateBalance, pendingPrivate,
/// holdsNft, entered, fresh}`.
export function walletSnapshot(o) {
    var x = o || {}
    return {
        publicBalance: normalizeDigits(x.publicBalance),
        privateBalance: normalizeDigits(x.privateBalance),
        pendingPrivate: normalizeDigits(x.pendingPrivate),
        holdsNft: x.holdsNft === true,
        entered: x.entered === true,
        fresh: x.fresh !== false
    }
}

/// Whether a transaction's result shows in the wallet now (`before` taken when it was sent):
/// faucet → more public LEZ; claim → holds a Pioneer; enter → in the room; else any balance move.
/// Only a fresh status counts.
export function txLanded(kind, before, now) {
    if (!before || !now || now.fresh === false) return false
    if (kind === "faucet") return compareDecimalStrings(now.publicBalance, before.publicBalance) > 0
    if (kind === "claim") return now.holdsNft === true
    if (kind === "enter") return now.entered === true
    return now.publicBalance !== before.publicBalance ||
        now.privateBalance !== before.privateBalance ||
        now.pendingPrivate !== before.pendingPrivate
}

// ── Proof requests from other apps (0.9, LP-0001 T4) ────────────────────────
// Another Basecamp app asks this wallet for a private proof that the person holds a Logos
// Pioneers NFT (request_membership_proof). The app polls pending_requests, shows the sheet before
// anything is proved, approves or says no, follows the proof, and brings the person back.

/// Every core call the sheet makes, in one place, so a change in the core is one edit here.
/// - progress: membership_proof_status read by this app for another app's request once
///   approved. Core 0.7.0 lets the owner read any app's request, so the sheet follows the
///   proof to its end; readProgressReply says when it can't (an unknown method, or a request
///   the core no longer has).
/// - topup / topupInfo: the core's owner-only `topup(action)` (0.7.0): "request" asks the faucet
///   for a top-up of this wallet's public account, "info" reads the route's amount and limits.
export var PROOF_SHEET_API = {
    pending: { method: "pending_requests", live: true },
    approve: { method: "approve_request", live: true },
    reject: { method: "reject_request", live: true },
    progress: { method: "membership_proof_status", live: true },
    topup: { method: "topup", live: true },
    topupInfo: { method: "topup", live: true }
}

/// The module call for `name` ("pending", "approve", "reject", "progress", "topup",
/// "topupInfo"), every argument as text: `{module, method, args}`, or null for a name the
/// adapter doesn't know.
export function proofSheetCall(name, requestId) {
    var c = PROOF_SHEET_API[name]
    if (!c) return null
    var id = String(requestId === undefined || requestId === null ? "" : requestId)
    var args = []
    if (name === "approve") args = [id, ""]
    else if (name === "reject" || name === "progress") args = [id]
    else if (name === "topup") args = ["request"]
    else if (name === "topupInfo") args = ["info"]
    return { module: CORE_MODULE, method: c.method, args: args }
}

/// How often the sheet reads the waiting requests, and a proof once approved (ms).
export var PROOF_SHEET_POLL_MS = 2000
export var PROOF_SHEET_PROGRESS_MS = 3000
/// A request waits this long for an answer (core/sdk.rs REQUEST_TTL_MS).
export var PROOF_REQUEST_TTL_MS = 10 * 60 * 1000
/// What a proof needs on hand in the private account, and what moving LEZ there costs
/// (core/config.rs DEFAULT_PROVE_FEE_RESERVE, DEFAULT_SHIELD_FEE_RESERVE).
export var PROOF_RESERVE = "9500000"
export var SHIELD_FEE = "5500000"

function parseReply(raw) {
    var v = raw
    for (var depth = 0; depth < 2 && typeof v === "string"; depth++) {
        try { v = JSON.parse(v) } catch (e) { break }
    }
    return v
}

function isPlainObject(v) {
    return v !== null && typeof v === "object" && !Array.isArray(v)
}

/// Plain text of at most `max` characters, without control characters.
function cleanLine(raw, max) {
    var s = String(raw === undefined || raw === null ? "" : raw).replace(/[\u0000-\u001f\u007f]/g, " ").trim()
    if (s.length > max) s = s.slice(0, max - 1) + "…"
    return s
}

/// A Basecamp module name as the core reports the caller: letters, digits, `_`, `-`, `.`.
function cleanAppName(raw) {
    var s = String(raw || "").trim()
    if (!/^[A-Za-z0-9_.-]{1,64}$/.test(s)) return ""
    return s
}

/// An app's display name from its package (the core's sheet): no control, zero-width or
/// direction characters, spaces collapsed, at most 40 characters; "" when none.
function cleanDisplayName(raw) {
    if (typeof raw !== "string") return ""
    var s = raw.replace(/[\u0000-\u001f\u007f-\u009f\u061c\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufeff]/g, " ")
    s = s.replace(/\s+/g, " ").trim()
    if (s.length > 40) s = s.slice(0, 40).trim()
    return s
}

/// A whole number of LEZ units given as text or a number, "" when it isn't one.
function digitsOf(raw) {
    var t = typeof raw === "number" && isFinite(raw) && raw >= 0 ? String(Math.floor(raw)) : (typeof raw === "string" ? raw.trim() : "")
    return /^[0-9]{1,30}$/.test(t) ? normalizeDigits(t) : ""
}

/// A collection's name from the core's sheet: plain words, at most 60 characters.
function cleanCollectionName(raw) {
    var s = cleanLine(raw, 61)
    if (s.length > 60 || !/^[A-Za-z0-9][A-Za-z0-9 .'&-]*$/.test(s)) return ""
    return s
}

// Words no line on the sheet may use: the pass isn't new each time, and the chain never sees
// the collection.
var SHEET_NEVER = /\bfresh\b|NFT of collection/i

/// One of the core's sheet lines, or "" when it has none or one the sheet can't show.
function coreSheetLine(raw) {
    if (typeof raw !== "string") return ""
    var s = cleanLine(raw, 241)
    if (s.length > 240 || SHEET_NEVER.test(s)) return ""
    return s
}

/// One of the core's sheet lists (1 to 6 lines), or [] when any line can't be shown (`bad`:
/// words this list may not use): the sheet then shows its own list, never part of the core's.
function coreSheetList(raw, bad) {
    if (!Array.isArray(raw) || raw.length < 1 || raw.length > 6) return []
    var out = []
    for (var i = 0; i < raw.length; i++) {
        var line = coreSheetLine(raw[i])
        if (line === "" || (bad && bad.test(line))) return []
        out.push(line)
    }
    return out
}

/// The membership proof requests waiting for this person, from a `pending_requests` reply:
/// `{ok, items, missing, error}`. Only off-chain proofs asked by another app open the sheet:
/// this app's own room proof is approved by its own button, and an on-chain request from
/// another app isn't something this wallet makes for other apps. Items run oldest first.
export function readProofRequests(raw, nowMs, selfApp) {
    var r = SDK.reply(raw)
    if (!r.ok) return { ok: false, items: [], missing: r.missing === true, error: String(r.error || "") }
    var list = Array.isArray(r.value) ? r.value : []
    var self = String(selfApp || APP_NAME)
    var now = Number(nowMs) || 0
    var items = []
    for (var i = 0; i < list.length; i++) {
        var q = list[i]
        if (!isPlainObject(q) || q.kind !== "membership_proof" || q.state !== "pending") continue
        var app = cleanAppName(q.app)
        if (app === "" || app === self) continue
        var sheet = isPlainObject(q.sheet) ? q.sheet : {}
        if (String(sheet.mode || "offchain") !== "offchain") continue
        var expires = Number(q.expires) || 0
        if (expires > 0 && now > 0 && expires <= now) continue
        var ttl = Number(sheet.ttl_ms !== undefined ? sheet.ttl_ms : sheet.ttl) || 0
        // The name Basecamp reported, when the core keeps it apart from the app's name (a call
        // through the app's backend module, `<app>_backend`).
        var caller = cleanAppName(sheet.caller)
        items.push({
            id: String(q.id || ""),
            app: app,
            caller: caller !== "" ? caller : app,
            // "needs_prover" or "downloading_prover" while the proving tools can't make it.
            check: String(q.check || sheet.check || ""),
            created: Number(q.created) || 0,
            expires: expires,
            program: String(sheet.program || ""),
            collection: String(sheet.collection || ""),
            purpose: cleanLine(sheet.purpose, 120),
            // The name the app's package gives it (core 0.7.0), "" when unread: always shown
            // with the module name, which the proof is bound to.
            displayName: cleanDisplayName(sheet.display_name),
            // The length the app asked for (ms); the pass is that rounded up to 1, 6 or 24 h.
            ttlMs: ttl > 0 ? ttl : 0,
            // How the wallet sets the pass window (core 0.7.0), for "good until about HH:MM".
            passMs: countOf(sheet.pass_ms),
            passQuantMs: countOf(sheet.pass_quant_ms),
            passSkewMs: countOf(sheet.pass_skew_ms),
            // The fee quote (core 0.7.0): likely at the base fees now, and at most.
            costLikely: digitsOf(sheet.cost_likely),
            costAtMost: digitsOf(sheet.cost_at_most),
            costOnHand: digitsOf(sheet.cost_on_hand),
            // The core's own facts (0.7.0 sheet), each "" or [] when it gives none.
            collectionName: cleanCollectionName(sheet.collection_name),
            chainSees: coreSheetList(sheet.chain_sees, null),
            nobodyLearns: coreSheetList(sheet.nobody_learns, /collection/i),
            time: coreSheetLine(sheet.time)
        })
    }
    items = items.filter(function(it) { return it.id !== "" })
    items.sort(function(a, b) { return a.created !== b.created ? (a.created < b.created ? -1 : 1) : (a.id < b.id ? -1 : (a.id > b.id ? 1 : 0)) })
    return { ok: true, items: items, missing: false, error: "" }
}

/// Whether request `id` is among `items` (from readProofRequests).
export function hasProofRequest(items, id) {
    var list = Array.isArray(items) ? items : []
    for (var i = 0; i < list.length; i++) if (list[i].id === id) return true
    return false
}

function subtractDecimalStrings(a, b) {
    var da = normalizeDigits(a)
    var db = normalizeDigits(b)
    if (compareDecimalStrings(da, db) <= 0) return "0"
    var out = ""
    var borrow = 0
    var j = db.length - 1
    for (var i = da.length - 1; i >= 0; i--, j--) {
        var d = (da.charCodeAt(i) - 48) - borrow - (j >= 0 ? db.charCodeAt(j) - 48 : 0)
        borrow = d < 0 ? 1 : 0
        out = String(d < 0 ? d + 10 : d) + out
    }
    return normalizeDigits(out)
}

/// What a proof would cost this wallet now: "enough" (the private account holds the reserve),
/// "shield" (the public account first moves LEZ to the private one, which costs SHIELD_FEE
/// more), or "short". As the core plans it (wallet.rs plan_shield_amount).
export function proofFunding(publicBal, privateBal, pendingPrivateBal) {
    var priv = addDecimalStrings(privateBal, pendingPrivateBal || "0")
    if (compareDecimalStrings(priv, PROOF_RESERVE) >= 0) return "enough"
    var gap = subtractDecimalStrings(PROOF_RESERVE, priv)
    if (compareDecimalStrings(publicBal, addDecimalStrings(gap, SHIELD_FEE)) >= 0) return "shield"
    return "short"
}

export function canAffordProof(publicBal, privateBal, pendingPrivateBal) {
    return proofFunding(publicBal, privateBal, pendingPrivateBal) !== "short"
}

/// The pass the helper makes for a requested length (ms): the smallest of 1, 6 and 24 hours
/// that covers it (core/sdk.rs pass_length); 0 when none was given.
export function passLengthMs(ms) {
    var t = Number(ms) || 0
    if (t <= 0) return 0
    var lengths = [3600000, 21600000, 86400000]
    for (var i = 0; i < lengths.length; i++) if (lengths[i] >= t) return lengths[i]
    return t
}

function passLengthWords(ms) {
    var h = Math.round(passLengthMs(ms) / 3600000)
    if (h <= 0) return ""
    return h === 1 ? "1 hour" : h + " hours"
}

/// The wallet's pass window rule (core sdk.rs PASS_QUANT_MS, PASS_SKEW_MS): a pass made now
/// starts at the last whole 10 minutes, 30 s back (a clock a little ahead is not trusted).
export var PASS_QUANT_MS = 600000
export var PASS_SKEW_MS = 30000

/// When a pass made at `nowMs` ends (ms): floor(now - skew, quant) + its length, as the wallet
/// sets it when proving starts. 0 when the length is unknown.
export function passEndsAt(nowMs, lengthMs, quantMs, skewMs) {
    var len = passLengthMs(lengthMs)
    var q = typeof quantMs === "number" && quantMs > 0 ? quantMs : PASS_QUANT_MS
    var k = typeof skewMs === "number" && skewMs >= 0 ? skewMs : PASS_SKEW_MS
    var now = Number(nowMs) || 0
    if (len <= 0 || now <= 0) return 0
    var start = Math.floor(Math.max(0, now - k) / q) * q
    return start + len
}

function two(n) { return (n < 10 ? "0" : "") + String(n) }

/// "14:00", "tomorrow 14:00" or "Mon 3 Jan 14:00" for a time in Unix ms (local time), as the
/// gate SDK words it.
export function clockTime(ms, nowMs) {
    var d = new Date(Number(ms))
    var hm = two(d.getHours()) + ":" + two(d.getMinutes())
    var now = new Date(nowMs === undefined || nowMs === null ? Date.now() : Number(nowMs))
    var dayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
    var t = d.getTime()
    if (t >= dayStart && t < dayStart + 86400000) return hm
    if (t >= dayStart + 86400000 && t < dayStart + 2 * 86400000) return "tomorrow " + hm
    var days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    var months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    return days[d.getDay()] + " " + String(d.getDate()) + " " + months[d.getMonth()] + " " + hm
}

/// What the sheet says about the pass before it is made: "That the pass is good until about
/// 18:20 (up to 1 hour from when you approve)."; the time moves on while the sheet waits.
export function passUntilLine(req, nowMs) {
    var r = req || {}
    var length = passLengthWords(r.passMs > 0 ? r.passMs : r.ttlMs)
    if (length === "") return "When the pass ends."
    var ends = passEndsAt(nowMs, r.passMs > 0 ? r.passMs : r.ttlMs, r.passQuantMs, r.passSkewMs)
    if (ends <= 0) return "That the pass is good for up to " + length + " from when you approve."
    return "That the pass is good until about " + clockTime(ends, nowMs) + " (up to " + length + " from when you approve)."
}

export var PROOF_SHEET_COLLECTION_NAME = "Logos Pioneers"
export var PROOF_SHEET_NOT_LISTED = "Not in the Registry"
/// What the asking app learns. The pass length comes from the request (core: the pass is the
/// asked length rounded up to 1, 6 or 24 hours).
export var PROOF_SHEET_PASS_NUMBER_LINE =
    "A pass number that is the same each time you prove with this NFT, so two apps that compare notes can tell the same holding proved to both."
/// What anyone watching the chain sees, when the core gives no list of its own (an older core).
export var PROOF_SHEET_PUBLIC_LIST = [
    "A short-lived pass, written on the chain through the Logos gate at this NFT's pass number.",
    "A private transaction that pays the fee.",
    "If the private account needs fee money: a move of test LEZ from your public account to your private account."
]
/// What nobody learns, when the core gives no list of its own.
export var PROOF_SHEET_HIDDEN_LIST = ["Which NFT you hold", "Which account holds it", "Your balances"]
export var PROOF_SHEET_REPLACE_LINE =
    "One pass per NFT: this proof replaces any pass you made before with this NFT, here or in another app, and a newer proof will replace this one."
/// The time, when the core doesn't say it; the sheet adds PROOF_SHEET_KEEP_OPEN to either.
export var PROOF_SHEET_TIME_LINE =
    "About 8 minutes of proving on this computer, using about 7.5 GB of memory."
export var PROOF_SHEET_KEEP_OPEN = "Keep Basecamp open until it's done."

/// The sheet shown before anything is proved, for one request from readProofRequests. `o`:
/// {collection (this wallet's Logos Pioneers collection id), program (its NFT program id),
/// publicBalance, privateBalance, pendingPrivate, balancesKnown, proverReady, holdsNftKnown,
/// holdsNft, topupReady, nowMs}.
/// Which words win: the core's facts (the pass length it makes, its time, what the chain sees
/// and what nobody learns, its collection name) in the app's wording where that is clearer: the
/// cost in this wallet's own numbers (the fee, the reserve and the move, as core/config.rs has
/// them, and what it holds now), the pass number and "one pass per NFT" lines. A core line that
/// calls the pass fresh, or the collection hidden or public, is never shown.
export function proofSheetModel(req, opts) {
    if (!req) return null
    var o = opts || {}
    var app = String(req.app || "")
    var name = String(req.collectionName || "") !== "" ? String(req.collectionName) : PROOF_SHEET_COLLECTION_NAME
    var ours = String(o.collection || "") !== "" && req.collection === String(o.collection)
        && (String(o.program || "") === "" || req.program === "" || req.program === String(o.program))
    var collectionLine = ours
        ? name + " · " + shortAccount(req.collection)
        : "A collection this wallet can't prove · " + (req.collection !== "" ? shortAccount(req.collection) : "none given")
    var learnsList = [
        "That you hold a " + name + " NFT.",
        passUntilLine(req, o.nowMs),
        PROOF_SHEET_PASS_NUMBER_LINE
    ]
    var chainSees = Array.isArray(req.chainSees) && req.chainSees.length > 0 ? req.chainSees : PROOF_SHEET_PUBLIC_LIST
    var hidden = Array.isArray(req.nobodyLearns) && req.nobodyLearns.length > 0 ? req.nobodyLearns : PROOF_SHEET_HIDDEN_LIST

    var funding = proofFunding(o.publicBalance, o.privateBalance, o.pendingPrivate)
    var known = o.balancesKnown !== false
    var onHand = String(req.costOnHand || "") !== "" ? String(req.costOnHand) : PROOF_RESERVE
    var cost = proofFeeWords(req) + ", taken from this wallet's private account, which needs about "
        + formatLez(onHand) + " in it for the proof"
    if (known && funding === "shield") cost += ". Moving LEZ into it first costs about " + formatLez(SHIELD_FEE) + " more"
    cost += "."
    var haveLine = known ? "You have " + lezTotalLine(o.publicBalance, o.privateBalance, o.pendingPrivate, "test LEZ") + "." : "Reading your balance…"
    var time = (String(req.time || "") !== "" ? String(req.time) : PROOF_SHEET_TIME_LINE) + " " + PROOF_SHEET_KEEP_OPEN

    var downloading = req.check === "downloading_prover"
    var needsProver = !downloading && (o.proverReady === false || req.check === "needs_prover")
    var noNft = o.holdsNftKnown === true && o.holdsNft !== true
    var isShort = known && funding === "short"
    var blocker = ""
    if (!ours) blocker = "Logos Pioneers can only prove the " + PROOF_SHEET_COLLECTION_NAME + " collection, so it can't make this proof. Press Not now."
    else if (noNft) blocker = "This wallet holds no " + name + " NFT yet. Claim one in Your Pioneer first, then ask again in " + app + "."
    else if (downloading) blocker = "Logos Pioneers is downloading its proving tools. Approve when they're in."
    else if (needsProver) blocker = "Logos Pioneers needs its proving tools first (one download). Press Install proving tools, then Approve."
    else if (isShort) blocker = "Not enough test LEZ for the fees: a proof needs about " + formatLez(PROOF_RESERVE) + " in the private account, or LEZ in the public account to move there. "
        + (o.topupReady === true ? "Press Get a top-up, then Approve." : "Add test LEZ to this wallet, then Approve.")

    var leftMs = (Number(req.expires) || 0) - (Number(o.nowMs) || 0)
    var mins = Math.max(1, Math.ceil(leftMs / 60000))
    var endsLine = leftMs > 0 ? "Waiting for your answer · this request ends in " + (mins === 1 ? "1 minute" : mins + " minutes") + "." : ""

    var label = appLabel(req)
    return {
        app: app,
        // The app as the sheet names it: its package's name beside its module name.
        appLabel: label,
        title: label + " asks you to prove you hold a " + name + " NFT",
        askedBy: (String(req.displayName || "") !== "" ? String(req.displayName) + " (" + app + ")" : app)
            + (req.caller && req.caller !== app ? " (Basecamp reports " + req.caller + ")" : "") + " · " + PROOF_SHEET_NOT_LISTED,
        askedByNote: String(req.displayName || "") !== ""
            ? "The name in brackets is the app's module name as Basecamp reports it, which the proof is bound to. The other name is its package's own and nobody checks it."
            : "The app's name as Basecamp reports it.",
        collection: collectionLine,
        collectionOk: ours,
        purpose: req.purpose !== "" ? req.purpose : "No reason given.",
        learnsList: learnsList,
        publicList: chainSees,
        hiddenList: hidden,
        cost: cost,
        have: haveLine,
        time: time,
        replace: PROOF_SHEET_REPLACE_LINE,
        endsLine: endsLine,
        needsProver: ours && !noNft && needsProver,
        needsTopup: ours && !noNft && isShort,
        blocker: blocker,
        canApprove: blocker === ""
    }
}

/// The app as the sheet names it: "My Club (my_club_ui)", or the module name alone.
export function appLabel(req) {
    var r = req || {}
    var app = String(r.app || "")
    var d = String(r.displayName || "")
    return d !== "" && d !== app ? d + " (" + app + ")" : app
}

/// The fee words, as the game claim sheet has them: the core's quote when it gives one ("About
/// 5,400,000 LEZ in network fees (at most 9,500,000)": likely at the base fees now), "At most …"
/// when it couldn't read the base fees, else this app's own figures.
export function proofFeeWords(req) {
    var r = req || {}
    var likely = String(r.costLikely || "")
    var most = String(r.costAtMost || "")
    if (likely !== "" && most !== "") return "About " + formatLez(likely) + " in network fees (at most " + formatCount(most) + ")"
    if (most !== "") return "At most " + formatLez(most) + " in network fees"
    return "About " + formatLez(COST_ESTIMATE.proveNet) + " in network fees (at most " + formatCount(PROOF_RESERVE) + ")"
}

export function proofSheetMoreLine(n) {
    var k = Math.floor(Number(n) || 0)
    if (k <= 0) return ""
    return k === 1 ? "1 more request is waiting after this one." : k + " more requests are waiting after this one."
}

export var PROOF_SHEET_STARTING_LINE = "Starting the proof…"
export var PROOF_SHEET_TELLING_LINE = "Saying no…"

/// What an approve_request reply means: `{ok, status, line, gone, ended, code, started, missing}`.
/// - ok: the proof started (`status` is its first state);
/// - started: it was already running (a second press, or an answer that came late);
/// - gone: the request ended before the press (expired, withdrawn or answered);
/// - ended: the press ended it with a code ("PROVER_MISSING: …", the 0.9 core): `code`;
/// - otherwise `line` says why nothing started, and the request still waits.
/// Approve refusals that end the request (it is failed in the core, and the app hears the code).
export var PROOF_APPROVE_ENDS = ["PROVER_MISSING"]

export function readApproveReply(raw, app) {
    var r = SDK.reply(raw)
    var name = String(app || "the app")
    if (r.ok) {
        var v = isPlainObject(r.value) ? r.value : {}
        return { ok: true, status: isPlainObject(v.status) ? v.status : { state: "checking" }, line: PROOF_SHEET_STARTING_LINE, gone: false, started: false, missing: false }
    }
    var err = String(r.error || "")
    var m = /Request is already '([a-z-]+)'/.exec(err)
    if (m && (m[1] === "running" || m[1] === "sent" || m[1] === "approved")) {
        return { ok: true, status: { state: "checking" }, line: PROOF_SHEET_STARTING_LINE, gone: false, started: true, missing: false }
    }
    if (m || /No such request/i.test(err)) {
        var expired = m !== null && m[1] === "expired"
        var cancelled = m !== null && m[1] === "cancelled"
        return { ok: false, status: null, gone: true, started: false, missing: false,
            line: expired ? requestGoneLine(name, true) : (cancelled ? requestGoneLine(name, false) : name + "'s request has already ended. Nothing was proved.") }
    }
    // Only these codes end the request when Approve is pressed (the 0.9 core marks it failed);
    // any other refusal (ACCOUNT_BUSY: another proof is running) leaves it waiting.
    var coded = /^([A-Z][A-Z_]{2,40}):/.exec(err)
    if (coded && PROOF_APPROVE_ENDS.indexOf(coded[1]) >= 0) {
        return { ok: false, status: null, gone: false, ended: true, code: coded[1], started: false, missing: false,
            line: proofFailureLine(coded[1], name) }
    }
    if (r.unclear === true || r.busy === true) {
        return { ok: false, status: null, gone: false, started: false, missing: false,
            line: "The wallet didn't answer in time. Press Approve again: a proof that already started won't start twice." }
    }
    return { ok: false, status: null, gone: false, started: false, missing: r.missing === true, line: approveRefusalLine(err, name) }
}

/// What a reject_request reply means: `{ok, gone, line}`.
export function readRejectReply(raw, app) {
    var r = SDK.reply(raw)
    var name = String(app || "the app")
    if (r.ok) return { ok: true, gone: false, line: declinedLine(name) }
    var g = readApproveReply(raw, name)
    if (g.gone) return { ok: false, gone: true, line: g.line }
    return { ok: false, gone: false, line: "That didn't go through. Press Not now again." }
}

/// Whether the sheet may make call `name` now: the core has it, or practice data answers it.
export function proofSheetCallable(name, stub) {
    var c = PROOF_SHEET_API[name]
    return !!c && (c.live === true || stub === true)
}

/// Words for an approval the core refused (the request still waits).
export function approveRefusalLine(errorText, app) {
    var t = String(errorText || "")
    var name = String(app || "the app")
    if (/on-chain membership proof request|only executes Logos Pioneers room calls|Unsupported request kind/i.test(t)) {
        return "This version of Logos Pioneers can't make proofs for other apps yet, so nothing was proved. Update Logos Pioneers, or press Not now to tell " + name + "."
    }
    if (/membership proof is already running/i.test(t)) {
        return "Another proof is being made on this computer. Approve again when it has finished (about 8 minutes)."
    }
    if (/proving tools|prover|helper/i.test(t)) {
        return "Logos Pioneers needs its proving tools first. Press Install proving tools, then Approve."
    }
    if (/UNSUPPORTED_COLLECTION/.test(t)) {
        return "Logos Pioneers can't prove this collection, so nothing was proved. Press Not now."
    }
    if (/NOT_A_MEMBER/.test(t)) {
        return "This wallet holds no " + PROOF_SHEET_COLLECTION_NAME + " NFT, so nothing was proved. Claim one in Your Pioneer first."
    }
    if (/still syncing/i.test(t)) return "Your wallet is still catching up with the network. Approve again in a minute."
    return "The proof didn't start. Press Approve to try again."
}

/// Words when a waiting request goes away without an answer here: it ran out of time
/// (`expired`), or the app withdrew it.
export function requestGoneLine(app, expired) {
    var name = String(app || "An app")
    if (expired) return name + "'s request ended: nobody approved it within 10 minutes. Nothing was proved."
    return name + " withdrew its request. Nothing was proved."
}

/// Whether a request that left the list ran out of time (else the app withdrew it).
export function requestExpired(req, nowMs) {
    var e = Number(req && req.expires) || 0
    return e > 0 && (Number(nowMs) || 0) >= e - 1000
}

export function declinedLine(app) {
    return "You said no. Nothing was proved, and " + String(app || "the app") + " has been told."
}

export function backLabel(app) {
    return "Back to " + String(app || "the app")
}

export function openingAppLine(app) {
    return "Opening " + String(app || "the app") + "… If it doesn't come forward, open it from Basecamp's menu."
}

/// The proof went out and the helper waits for its block (core 0.7.0 says so at once).
export var PROOF_SENT_LINE = "Sent · waiting for a block"

/// Whether Basecamp's answer to basecamp.apps.launch says the app came forward ("ok means
/// you are there"): a reply that isn't a refusal.
export function launchCameForward(reply) {
    var v = reply
    if (typeof v === "string") { try { v = JSON.parse(v) } catch (e) { return false } }
    if (!isPlainObject(v)) return false
    if (v.ok === false || v.success === false) return false
    return v.ok === true || v.success === true
}

/// A proof's state once approved, for the sheet: `{phase, line, tone, detail}` where phase is
/// "progress", "done" or "failed". `status` is the canonical proof status
/// ({state, elapsed_seconds, code, plain_message, sent}).
export function proofSheetProgress(status, app, topupReady, nowMs) {
    var s = isPlainObject(status) ? status : {}
    var st = String(s.state || "")
    var name = String(app || "the app")
    if (st === "ready") {
        var ends = isPlainObject(s.proof) ? Number(s.proof.expires_at) || 0 : 0
        var until = ends > 0 ? ", good until " + clockTime(ends, nowMs) : ""
        return { phase: "done", line: "Done. " + name + " has its pass" + until + ".", tone: "good", detail: "" }
    }
    if (st === "failed") return { phase: "failed", line: proofFailureLine(String(s.code || ""), name, topupReady), tone: "bad", detail: feeShortWords(cleanLine(s.plain_message, 240)) }
    if (st === "rejected") return { phase: "failed", line: declinedLine(name), tone: "", detail: "" }
    if (st === "cancelled") return { phase: "failed", line: name + " stopped the request. Nothing was proved.", tone: "", detail: "" }
    if (st === "expired") return { phase: "failed", line: requestGoneLine(name, true), tone: "", detail: "" }
    if (st === "proving") {
        var min = Math.floor((Number(s.elapsed_seconds) || 0) / 60)
        if (min < 1) return { phase: "progress", line: "Proving on this computer · about 8 min", tone: "", detail: "" }
        if (min <= 10) return { phase: "progress", line: "Proving on this computer · " + min + " min of about 8", tone: "", detail: "" }
        return { phase: "progress", line: "Proving on this computer · " + min + " min (it can take longer)", tone: "", detail: "" }
    }
    if (st === "sending") return { phase: "progress", line: "Sending the proof…", tone: "", detail: "" }
    if (st === "waiting-for-block") {
        if (s.sent === "shield") return { phase: "progress", line: "Moving LEZ into your private account · waiting for a block", tone: "", detail: "" }
        return { phase: "progress", line: PROOF_SENT_LINE, tone: "", detail: "" }
    }
    return { phase: "progress", line: "Checking your wallet…", tone: "", detail: "" }
}

/// The wallet module's own words when the fees are short, with a number people can read (0.10.8).
/// Any other text comes back as it is.
export function feeShortWords(text) {
    var t = String(text || "")
    var m = /^Not enough test LEZ yet: need [0-9]+ more in your private account \(plus [0-9]+ move fee\); short by ([0-9]+)\./.exec(t)
    return m ? "The fees need " + formatLez(m[1]) + " more than this wallet has." : t
}

/// Words for a proof that stopped, by the core's code; each ends with what to do next.
export function proofFailureLine(code, app, topupReady) {
    var name = String(app || "the app")
    var c = String(code || "")
    if (c === "PROVER_MISSING") return "Logos Pioneers needs its proving tools, so nothing was proved. Install them, then try again in " + name + "."
    if (c === "NOT_A_MEMBER") return "This wallet holds no " + PROOF_SHEET_COLLECTION_NAME + " NFT, so nothing was proved. Claim one in Your Pioneer first."
    if (c === "UNSUPPORTED_COLLECTION") return "Logos Pioneers can't prove this collection, so nothing was proved."
    if (c === "FEE_RESERVE") return "Not enough test LEZ for the fees, so nothing was proved. "
        + (topupReady === true ? "Press Get a top-up" : "Add test LEZ to this wallet") + ", then try again in " + name + "."
    if (c === "PROVER_OUT_OF_MEMORY") return "This computer ran out of memory while proving. Close other apps (proving needs about 7.5 GB), then try again in " + name + "."
    if (c === "RPC_UNREACHABLE") return "Logos Pioneers couldn't reach the network. Check your internet connection, then try again in " + name + "."
    if (c === "ACCOUNT_BUSY") return "Your wallet was busy with another task. Try again in " + name + " when it has finished."
    if (c === "PROOF_ON_ITS_WAY") return "An earlier proof is still on its way. Wait a minute, then try again in " + name + "."
    if (c === "OUT_OF_WINDOW") return "The proof reached the network too late to use. Try again in " + name + "."
    return "The proof couldn't be made, so nothing was proved. Try again in " + name + "."
}

/// What a progress read means: `{ok, status, missing, gone}`. The sheet stops following and
/// says where to look when the core has no such read (`missing`: an unknown method), or no
/// longer has the request (`gone`). Core 0.7.0 lets this app read any app's request.
export function readProgressReply(raw) {
    var r = SDK.reply(raw)
    if (!r.ok) {
        var err = String(r.error || "")
        return { ok: false, status: null, missing: r.missing === true || /no such method|unknown method|not a method/i.test(err),
            gone: /No such membership proof request/i.test(err) }
    }
    var v = isPlainObject(r.value) ? r.value : {}
    var st = isPlainObject(v.status) ? v.status : null
    if (!st) {
        var s = String(v.state || "")
        if (s === "rejected" || s === "cancelled" || s === "expired") st = { state: s }
        else if (s === "done") st = { state: "ready" }
        else if (s === "failed") st = { state: "failed", code: String(v.error_code || ""), plain_message: String(v.error || "") }
    }
    return { ok: st !== null, status: st, missing: false, gone: false }
}

/// When the sheet can't follow an approved proof (readProgressReply missing or gone).
export function progressUnknownLine(app) {
    var name = String(app || "the app")
    return "Approved. Logos Pioneers can't follow this proof here, so " + name + " shows how it goes."
}

// ── Get a top-up (faucet route /faucet/pioneers/topup, through the core's topup) ──
export var TOPUP_LABEL = "Get a top-up"
export var TOPUP_BUSY_LABEL = "Asking…"
export var TOPUP_ASKING_LINE = "Asking the faucet for a top-up…"
export var TOPUP_NOT_YET_LINE = "This version of Logos Pioneers can't ask for top-ups yet. Update it, then try again."
/// The route's amount and limits until topup("info") answers (the faucet's defaults).
export var TOPUP_DEFAULTS = { amount: "20000000", hoursBetween: 24, perWindow: 3, windowDays: 30 }
export var TOPUP_AMOUNT = TOPUP_DEFAULTS.amount

/// A whole count from the faucet ("24" or 24), or -1.
function countOf(raw) {
    if (typeof raw === "number") return isFinite(raw) && raw >= 0 && Math.floor(raw) === raw ? raw : -1
    if (typeof raw === "string" && /^[0-9]{1,9}$/.test(raw.trim())) return parseInt(raw.trim(), 10)
    return -1
}

/// What topup("info") says: `{ok, amount, hoursBetween, perWindow, windowDays, perDay, paused,
/// leftToday}`, each count -1 (and amount "") when the faucet didn't give it.
export function readTopupInfo(raw) {
    var v = parseReply(raw)
    if (isPlainObject(v) && v.success !== undefined) v = v.success === true && isPlainObject(v.value) ? v.value : null
    if (!isPlainObject(v) || v.ok !== true) {
        return { ok: false, amount: "", hoursBetween: -1, perWindow: -1, windowDays: -1, perDay: -1, paused: false, leftToday: -1, nextMs: 0 }
    }
    var a = typeof v.amount === "number" ? String(v.amount) : (typeof v.amount === "string" ? v.amount.trim() : "")
    var amount = /^[0-9]{1,30}$/.test(a) ? normalizeDigits(a) : ""
    return {
        ok: true,
        amount: amount !== "0" ? amount : "",
        hoursBetween: countOf(v.min_hours_between),
        perWindow: countOf(v.per_window),
        windowDays: countOf(v.window_days),
        perDay: countOf(v.per_day),
        paused: v.paused === true,
        leftToday: countOf(v.left_today),
        // When this wallet may ask again (core 0.7.0, ms; 0: now or unknown).
        nextMs: countOf(v.next_topup_ms) > 0 ? countOf(v.next_topup_ms) : 0
    }
}

/// The route's numbers to word: the faucet's, else the defaults.
function topupRules(info) {
    var i = isPlainObject(info) && info.ok === true ? info : {}
    return {
        amount: String(i.amount || "") !== "" ? String(i.amount) : TOPUP_DEFAULTS.amount,
        hoursBetween: i.hoursBetween > 0 ? i.hoursBetween : TOPUP_DEFAULTS.hoursBetween,
        perWindow: i.perWindow > 0 ? i.perWindow : TOPUP_DEFAULTS.perWindow,
        windowDays: i.windowDays > 0 ? i.windowDays : TOPUP_DEFAULTS.windowDays,
        paused: i.paused === true,
        leftToday: typeof i.leftToday === "number" ? i.leftToday : -1
    }
}

function everyWords(hours) {
    if (hours === 24) return "once a day"
    if (hours === 1) return "once an hour"
    if (hours % 24 === 0) return "once every " + (hours / 24) + " days"
    return "once every " + hours + " hours"
}

function gapWords(hours) {
    if (hours === 24) return "a day"
    if (hours === 1) return "an hour"
    if (hours % 24 === 0) return (hours / 24) + " days"
    return hours + " hours"
}

/// "A top-up adds 20,000,000 LEZ: once a day, up to 3 times in 30 days.", with the faucet's own
/// numbers once topup("info") has answered, and whether it pays now.
export function topupRulesLine(info) {
    var r = topupRules(info)
    var line = "A top-up adds " + formatLez(r.amount) + ": " + everyWords(r.hoursBetween) + ", up to "
        + (r.perWindow === 1 ? "once" : r.perWindow + " times") + " in " + r.windowDays + (r.windowDays === 1 ? " day." : " days.")
    if (r.paused) line += " Top-ups are paused for now."
    else if (r.leftToday === 0) line += " Today's top-ups are all given out."
    return line
}

/// Words for each faucet refusal code, ending in what to do next. `retryAfter` is the faucet's
/// own time text ("2026-12-27 14:05 UTC"), `info` the route's numbers (readTopupInfo), and
/// `coreWords` the core's words, used for a code the app has no words of its own for.
export function topupRefusalLine(code, retryAfter, info, coreWords) {
    var c = String(code || "")
    var r = topupRules(info)
    var after = typeof retryAfter === "string" ? cleanLine(retryAfter, 40) : ""
    var at = after !== "" ? " Try again after " + after + "." : ""
    if (c === "TOO_SOON") return "You had a top-up less than " + gapWords(r.hoursBetween) + " ago. There's one " + everyWords(r.hoursBetween).replace(/^once /, "") + "."
        + (at !== "" ? at : (r.hoursBetween === 24 ? " Try again tomorrow." : " Try again later."))
    if (c === "WINDOW_LIMIT") return "You've had " + r.perWindow + (r.perWindow === 1 ? " top-up" : " top-ups") + " in the last " + r.windowDays
        + (r.windowDays === 1 ? " day" : " days") + ", the most there is." + (at !== "" ? at : " Try again later.")
    if (c === "NOT_A_PIONEER") return "Top-ups are only for accounts that got their first test LEZ from the Logos Pioneers faucet (step 1)."
    if (c === "DAILY_LIMIT") return "Today's top-ups are all given out. Try again tomorrow."
    if (c === "PAUSED") return "Top-ups are paused for now. Try again later."
    if (c === "BUSY") return "The faucet is busy sending. Try again in a minute."
    if (c === "CHAIN_UNREACHABLE") return "The faucet can't reach the testnet right now. Try again in a few minutes."
    if (c === "FAUCET_EMPTY") return "The faucet is empty until its next refill. Try again later."
    if (c === "SEND_FAILED") return "The faucet couldn't send the top-up. Try again in a few minutes."
    if (c === "SEND_HELD") return "The faucet couldn't tell whether your top-up went out. Check your balance in an hour before asking again."
    if (c === "NOT_FOUND" || c === "CLOSED") return "Top-ups aren't offered on this network."
    if (c === "BAD_REQUEST" || c === "BAD_ACCOUNT" || c === "SEND_INITIAL_KEY") return "The faucet didn't accept this wallet's public account, so nothing was sent."
    if (c === "UNREACHABLE") return "Couldn't reach the faucet. Check your internet connection, then try again."
    if (c === "NO_ACCOUNT") return "This wallet has no public account yet. Wait until Your Pioneer shows it, then try again."
    if (c === "BAD_URL") return "The faucet address in Settings isn't a valid https address. Fix it or reset it, then try again."
    if (c === "UNREADABLE") return "The faucet's answer couldn't be read. Try again later."
    var said = coreSheetLine(coreWords)
    if (said !== "") return said
    return "The faucet couldn't send a top-up right now. Try again later."
}

export function topupSentLine(amount) {
    var a = normalizeDigits(amount)
    return "A top-up of " + formatLez(a !== "0" ? a : TOPUP_AMOUNT) + " is on its way. It arrives in a few minutes."
}

/// Once the public balance has gone up after a top-up was sent.
export function topupArrivedLine(amount) {
    var a = normalizeDigits(amount)
    return "Arrived: " + formatLez(a !== "0" ? a : TOPUP_AMOUNT) + " is in your public account."
}

/// Whether a sent top-up has arrived: the public balance is above what it was when sent.
export function topupArrived(publicBefore, publicNow) {
    return compareDecimalStrings(normalizeDigits(publicNow), normalizeDigits(publicBefore)) > 0
}

/// "Next top-up after tomorrow 18:05." while that time is still to come, else "".
export function topupNextLine(nextMs, nowMs) {
    var t = Number(nextMs) || 0
    var now = Number(nowMs) || Date.now()
    if (t <= now) return ""
    return "Next top-up after " + clockTime(t, now) + "."
}

/// What a top-up reply means: `{ok, line, amount, code, missing}`. Takes the core's answer
/// ({ok: true, code: "SENT", amount, tx} or {ok: false, code, words, retry_after}), the faucet's
/// own ({ok, amount, tx} or {error, code, retry_after}), or the {success, value, error}
/// envelope (an error text may start with the code: "TOO_SOON: …"). `info`: readTopupInfo.
export function readTopupReply(raw, info) {
    var v = parseReply(raw)
    if (isPlainObject(v) && v.success !== undefined) {
        if (v.success === true) v = isPlainObject(v.value) ? v.value : { ok: true }
        else {
            var e = isPlainObject(v.error) ? v.error : { error: String(v.error || "") }
            v = { ok: false, error: e.error, code: e.code, retry_after: e.retry_after, words: e.words, busy: v.busy }
        }
    }
    if (!isPlainObject(v)) {
        var said = String(raw === undefined || raw === null ? "" : raw)
        var missing = /no such method|unknown method|method not found|not a method/i.test(said)
        return { ok: false, line: missing ? TOPUP_NOT_YET_LINE : topupRefusalLine("", "", info, ""), amount: "0", code: "", missing: missing }
    }
    if (v.ok === true || (v.ok === undefined && v.tx && !v.error)) {
        var next = countOf(v.next_topup_ms)
        return { ok: true, line: topupSentLine(v.amount), amount: normalizeDigits(v.amount), code: "", missing: false, nextMs: next > 0 ? next : 0 }
    }
    var code = String(v.code || "")
    if (code === "") {
        var m = /^([A-Z][A-Z_]{2,30}):/.exec(String(v.error || ""))
        if (m) code = m[1]
    }
    if (code === "" && v.busy === true) code = "BUSY"
    return { ok: false, line: topupRefusalLine(code, v.retry_after, info, v.words), amount: "0", code: code, missing: false }
}

/// Whether the wallet card offers Get a top-up: the built-in wallet, for an account the
/// Logos Pioneers faucet paid before (others get NOT_A_PIONEER).
export function topupOffered(o) {
    var x = o || {}
    if (x.namesWallet === true) return false
    return x.faucetClaimed === true || x.holdsNft === true
}

/// The line above Get a top-up on the wallet card (`info`: readTopupInfo, or null).
export function topupHintLine(publicBal, privateBal, pendingPrivateBal, info) {
    var rules = topupRulesLine(info)
    if (canAffordProof(publicBal, privateBal, pendingPrivateBal)) return "Enough test LEZ for a membership proof. " + rules
    return "Not enough test LEZ for a membership proof (it needs about " + formatLez(PROOF_RESERVE) + " in the private account). " + rules
}
