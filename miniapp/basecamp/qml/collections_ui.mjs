// SPDX-License-Identifier: MIT OR Apache-2.0
// Pure view-model, form validation, list verification/merge, and status copy for the
// Logos Pioneers Collections tab. Pure Qt 6.9.2 / 6.11 V4 JavaScript (no ?., ??, BigInt,
// async/await, class, TextEncoder, or reserved words after a dot).

import { PROMPT_DRAWERS } from "./networks.mjs"

export var MAX_COLLECTIONS = 200
export var MAX_NAME_BYTES = 64
export var MAX_COPIES = 11111
// A collection only its minter claims from (mint v3, Finisher NFTs) may have more copies.
export var MAX_MINTER_COPIES = 1000000
export var MAX_DESCRIPTION_BYTES = 280
export var MAX_URI_BYTES = 256
export var MAX_STORED_BYTES = 1048576
export var MAX_SOURCE_SIDE = 2048
// List thumbnails and previews (boxes up to 96 px); the big view asks for BIG_SIDE on demand.
export var THUMB_SIDE = 160
export var BIG_SIDE = 512
export var BIG_VIEW_MAX = 480
// One picture per copy (mint v2): at most this many pictures, each at most this many bytes
// stored; the faucet pays for the first DEFAULT_MAX_PAID_PICTURES, the creator for the rest.
export var MAX_PER_COPY_PICTURES = 1000
export var MAX_PER_COPY_STORED_BYTES = 262144
export var DEFAULT_MAX_PAID_PICTURES = 100
export var ART_LIST_MAGIC = "pioneers-art-list/v1"

export var TAB_PIONEER = "pioneer"
export var TAB_COLLECTIONS = "collections"
export var TAB_PORTRAITS = "portraits"

export var NOT_ENTERED_LINE = "Claiming and adding collections are for Pioneers who entered the room. Game NFTs from LNS Browser and NFTs you claim from another app, like Zombies, don't need it."
export var COST_FAUCET_LINE = "Paid by the Logos Pioneers faucet"
export var SOLD_OUT_LINE = "All copies are taken."
export var EMPTY_COLLECTIONS_LINE = "No collections are listed yet."

export var COLLECTION_STUB_MODES = [
    "collections-not-entered",
    "collections-empty",
    "collections-list-3",
    "claiming",
    "collections-claimed",
    "add-form",
    "add-form-multi",
    "collections-claimed-percopy",
    "add-pending",
    "add-done",
    "faucet-refused",
    "add-resume",
    "add-adopted",
    "add-form-prover",
    "add-resume-prover",
    "collections-prover",
    "collections-sent-prover",
    "add-error-prover",
    "claim-refused-prover"
]
// The same screens without the proving tools (0.8.0): Add collection, Resume and Claim wait. Also
// a claim already sent, which Claim follows ("collections-sent-prover"), and the Try again of an
// add with the form closed ("add-error-prover") or of a claim above the list ("claim-refused-prover").
export var COLLECTION_NO_PROVER_MODES = ["add-form-prover", "add-resume-prover", "collections-prover",
    "collections-sent-prover", "add-error-prover", "claim-refused-prover"]

export function isCollectionStubMode(mode) {
    var m = String(mode || "")
    for (var i = 0; i < COLLECTION_STUB_MODES.length; i++) {
        if (COLLECTION_STUB_MODES[i] === m) return true
    }
    return false
}

export function utf8ByteLength(text) {
    var s = String(text || "")
    var total = 0
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c < 0x80) {
            total += 1
        } else if (c < 0x800) {
            total += 2
        } else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
            var next = s.charCodeAt(i + 1)
            if (next >= 0xdc00 && next <= 0xdfff) {
                total += 4
                i += 1
            } else {
                total += 3
            }
        } else {
            total += 3
        }
    }
    return total
}

export function hasControlChar(text) {
    var s = String(text || "")
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c < 0x20 || (c >= 0x7f && c <= 0x9f)) return true
    }
    return false
}

export function cleanText(text, maxLen) {
    var s = String(text || "")
    var out = ""
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c < 0x20 || (c >= 0x7f && c <= 0x9f)) {
            out += " "
        } else {
            out += s.charAt(i)
        }
    }
    out = out.trim()
    if (maxLen && out.length > maxLen) {
        return out.slice(0, maxLen)
    }
    return out
}

export function stripPrefix(acct) {
    var s = String(acct || "").trim()
    if (s.indexOf("Public/") === 0) return s.slice(7)
    if (s.indexOf("Private/") === 0) return s.slice(8)
    return s
}

export function shortAccount(acct) {
    var bare = stripPrefix(acct)
    if (bare.length <= 14) return bare
    return bare.slice(0, 6) + "…" + bare.slice(bare.length - 4)
}

export function formatCreator(creator, lnsNames) {
    var bare = stripPrefix(creator)
    if (!bare) return ""
    var map = lnsNames || {}
    var hit = map[bare]
    if (typeof hit === "string" && hit.trim() !== "") {
        return cleanText(hit, 64)
    }
    return shortAccount(bare)
}

export function formatNumber(n) {
    var num = Math.max(0, Math.floor(Number(n) || 0))
    var s = String(num)
    var out = ""
    for (var i = 0; i < s.length; i++) {
        if (i > 0 && (s.length - i) % 3 === 0) out += ","
        out += s.charAt(i)
    }
    return out
}

export function validateCollectionName(raw) {
    var text = String(raw || "")
    var bytes = utf8ByteLength(text)
    if (text.trim() === "") {
        return { ok: false, bytes: bytes, maxBytes: MAX_NAME_BYTES, error: "Enter a collection name.", clean: "" }
    }
    if (hasControlChar(text)) {
        return {
            ok: false,
            bytes: bytes,
            maxBytes: MAX_NAME_BYTES,
            error: "Collection name cannot contain control characters or line breaks.",
            clean: ""
        }
    }
    if (bytes > MAX_NAME_BYTES) {
        return {
            ok: false,
            bytes: bytes,
            maxBytes: MAX_NAME_BYTES,
            error: "Collection name is " + bytes + " bytes (maximum is " + MAX_NAME_BYTES + " bytes).",
            clean: ""
        }
    }
    return { ok: true, bytes: bytes, maxBytes: MAX_NAME_BYTES, error: "", clean: text }
}

export function validateCopies(raw) {
    var s = String(raw === undefined || raw === null ? "" : raw).trim()
    if (s === "" || !/^[0-9]+$/.test(s)) {
        return { ok: false, copies: 0, supply: 0, error: "Enter a whole number of copies from 1 to 11,111." }
    }
    var n = parseInt(s, 10)
    if (isNaN(n) || n < 1 || n > MAX_COPIES) {
        return { ok: false, copies: 0, supply: 0, error: "Copies must be between 1 and 11,111." }
    }
    return { ok: true, copies: n, supply: n + 1, error: "" }
}

// An LNS name typed where a picture address goes: alice, @alice or lns:alice. Mirrors
// lns::name_from_input in the core: a bare cid (mixed-case base58) is never taken for a name.
export function lnsNameFromInput(raw) {
    var t = String(raw || "").trim()
    if (t === "" || t.indexOf("cid://") === 0) return { isName: false, name: "", error: "" }
    var explicit = false
    var bare = t
    if (bare.charAt(0) === "@") { explicit = true; bare = bare.slice(1) }
    else if (bare.slice(0, 4).toLowerCase() === "lns:") { explicit = true; bare = bare.slice(4) }
    bare = bare.trim()
    if (!explicit && /[A-Z]/.test(bare)) return { isName: false, name: "", error: "" }
    var label = bare.toLowerCase()
    var valid = label.length > 0 && label.length <= 32 && /^[a-z0-9-]+$/.test(label)
        && label.charAt(0) !== "-" && label.charAt(label.length - 1) !== "-" && label.indexOf("--") < 0
    if (valid) return { isName: true, name: label, error: "" }
    if (explicit) return { isName: false, name: "", error: "That isn't an LNS name (lowercase letters, digits and single dashes)." }
    return { isName: false, name: "", error: "" }
}

export function validateCidInput(raw) {
    var s = String(raw || "").trim()
    if (s === "") {
        return { ok: false, uri: "", name: "", error: "Paste a cid:// picture address or an LNS name." }
    }
    var nm = lnsNameFromInput(s)
    if (nm.isName) return { ok: true, uri: "", name: nm.name, error: "" }
    if (nm.error) return { ok: false, uri: "", name: "", error: nm.error }
    if (utf8ByteLength(s) > MAX_URI_BYTES) {
        return { ok: false, uri: "", name: "", error: "Picture address is too long (maximum 256 bytes)." }
    }
    if (hasControlChar(s) || /\s/.test(s)) {
        return { ok: false, uri: "", name: "", error: "Picture address cannot contain spaces or control characters." }
    }
    var bare = s.indexOf("cid://") === 0 ? s.slice(6) : s
    if (bare.indexOf("z") !== 0 || bare.length < 16 || !/^[1-9A-HJ-NP-Za-km-z]+$/.test(bare)) {
        return { ok: false, uri: "", name: "", error: "Enter a cid://z… picture address or an LNS name." }
    }
    return { ok: true, uri: "cid://" + bare, name: "", error: "" }
}

export function dialogPath(raw) {
    var s = String(raw || "").trim()
    if (s === "") return ""
    if (s.indexOf("file://localhost/") === 0) {
        return "/" + decodeURIComponent(s.slice(17))
    }
    if (s.indexOf("file://") === 0) {
        return decodeURIComponent(s.slice(7))
    }
    return s
}

// Compares file names the way people number them: "2.png" before "10.png".
export function naturalCompare(a, b) {
    var x = String(a || "").toLowerCase()
    var y = String(b || "").toLowerCase()
    var re = /(\d+|\D+)/g
    var xs = x.match(re) || []
    var ys = y.match(re) || []
    for (var i = 0; i < Math.min(xs.length, ys.length); i++) {
        var p = xs[i]
        var q = ys[i]
        if (p === q) continue
        var pn = /^\d/.test(p)
        var qn = /^\d/.test(q)
        if (pn && qn) {
            var d = parseInt(p, 10) - parseInt(q, 10)
            if (d !== 0) return d < 0 ? -1 : 1
            if (p.length !== q.length) return p.length < q.length ? -1 : 1
            continue
        }
        return p < q ? -1 : 1
    }
    if (xs.length !== ys.length) return xs.length < ys.length ? -1 : 1
    return 0
}

export function fileNameOf(path) {
    var p = String(path || "")
    var cut = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"))
    return cut >= 0 ? p.slice(cut + 1) : p
}

// Dialog picks (file:// URLs or paths) as plain paths in copy order: sorted by file name.
export function sortPicturePaths(picks) {
    var arr = Array.isArray(picks) ? picks : []
    var out = []
    for (var i = 0; i < arr.length; i++) {
        var p = dialogPath(arr[i])
        if (p !== "") out.push(p)
    }
    out.sort(function(a, b) {
        var c = naturalCompare(fileNameOf(a), fileNameOf(b))
        return c !== 0 ? c : (a < b ? -1 : (a > b ? 1 : 0))
    })
    return out
}

function listBytesEstimate(count) {
    return ART_LIST_MAGIC.length + 1 + count * 64
}

// Who pays for a one-picture-per-copy collection, mirroring the core (jobs.rs per_copy_cost):
// the faucet pays the base create plus up to `create_max_paid_pictures` pictures; the creator's
// own account pays for the rest. `offer` is collections_list's per_copy; `stored` lists each
// picture's stored bytes in copy order. Returns null when the faucet doesn't price pictures.
export function perCopyCost(offer, stored) {
    var o = offer || {}
    var perPicture = Number(o.create_per_picture)
    if (!(o.create_per_picture !== undefined && o.create_per_picture !== null && String(o.create_per_picture) !== "") || isNaN(perPicture)) {
        return null
    }
    var sizes = Array.isArray(stored) ? stored : []
    var maxPaid = Math.floor(Number(o.create_max_paid_pictures) || DEFAULT_MAX_PAID_PICTURES)
    var overhead = Number(o.create_overhead) || 0
    var perByte = Number(o.create_per_byte) || 0
    var flat = Number(o.create_amount) || 0
    var n = sizes.length
    var paid = Math.min(n, maxPaid)
    var faucetStored = listBytesEstimate(n)
    for (var i = 0; i < paid; i++) faucetStored += Math.max(0, Number(sizes[i]) || 0)
    var faucetNeed = Math.max(flat, overhead + perPicture * paid + perByte * faucetStored)
    var creatorShare = 0
    for (var j = paid; j < n; j++) creatorShare += perPicture + perByte * Math.max(0, Number(sizes[j]) || 0)
    return { pictures: n, paidPictures: paid, faucetNeed: faucetNeed, creatorShare: creatorShare }
}

// The core asks the faucet only when the account can't cover the whole cost itself.
function ownAccountPaysLine(need) {
    return "Your Pioneers account pays for all of it, about " + formatNumber(need)
        + " LEZ: it already holds enough, so the faucet isn't asked."
}

// The cost line for a one-picture collection whose picture stores `stored` bytes (0 for a picture
// already on chain), mirroring the core (jobs.rs CreatePricing::need).
export function singleCostLine(offer, stored, balance) {
    var o = offer || {}
    var flat = Number(o.create_amount) || 15000000
    var overhead = Number(o.create_overhead) || 6000000
    var perByte = Number(o.create_per_byte) || 21
    var need = Math.max(flat, overhead + perByte * Math.max(0, Number(stored) || 0))
    var known = balance !== null && balance !== undefined && String(balance) !== ""
    return known && Number(balance) >= need ? ownAccountPaysLine(need) : COST_FAUCET_LINE
}

// The plain cost line for the add form, and whether the creator's account is short.
// `balance` is the Pioneers account's balance ("" or null = not known yet).
export function perCopyCostLine(cost, balance) {
    if (!cost) return { line: "The faucet can't pay for one picture per copy yet.", short: true }
    var known = balance !== null && balance !== undefined && String(balance) !== ""
    var bal = known ? Math.max(0, Number(balance) || 0) : 0
    if (known && bal >= cost.faucetNeed + cost.creatorShare) {
        return { line: ownAccountPaysLine(cost.faucetNeed + cost.creatorShare), short: false }
    }
    if (cost.creatorShare <= 0) {
        return { line: COST_FAUCET_LINE + " (all " + formatNumber(cost.pictures) + " pictures).", short: false }
    }
    var line = "The faucet pays for " + formatNumber(cost.paidPictures) + " pictures. Pictures "
        + formatNumber(cost.paidPictures + 1) + " to " + formatNumber(cost.pictures)
        + " cost about " + formatNumber(cost.creatorShare) + " LEZ from your Pioneers account."
    if (known && bal < cost.creatorShare) {
        line += " It holds " + formatNumber(bal) + " LEZ: add " + formatNumber(cost.creatorShare - bal) + " LEZ more first."
        return { line: line, short: true }
    }
    return { line: line, short: false }
}

// ── The proving tools (0.8.0) ──
// The Pioneers helper simulates each public send with RISC Zero's prover before it goes out, so
// adding a collection (storing its pictures and its picture list, then creating it) and claiming
// a copy need them, with Names Wallet too: Collections always run on the Pioneers helper and wallet.
var PROVER_NEEDS = { add: "Adding a collection", resume: "Finishing this collection", claim: "Claiming a copy" }
var PROVER_BUTTON = { add: "Add collection", resume: "Resume", claim: "Claim" }

// The line beside Add collection ("add"), an unfinished collection's Resume ("resume") or the
// list's Claim buttons ("claim") while they wait for the proving tools. `button` names the
// button beside it when that is another one (a "Try again").
export function proverWaitLine(kind, installConfigured, helperOutdated, button) {
    var k = Object.prototype.hasOwnProperty.call(PROVER_NEEDS, String(kind)) ? String(kind) : "add"
    var b = typeof button === "string" && button !== "" ? button : PROVER_BUTTON[k]
    var needs = PROVER_NEEDS[k] + " needs Logos Pioneers' proving tools, which "
    if (installConfigured !== true) return needs + "aren't installed, and their download isn't set up on this network yet."
    if (helperOutdated === true) return needs + "need an update. Update them here: " + b + " turns on by itself once they're ready."
    return needs + "aren't installed yet. Install them here: " + b + " turns on by itself once they're ready."
}

// Whether adding a collection (no unfinished one) or resuming this unfinished one still sends
// something itself: until it is on chain (its config is known). After that only the faucet lists
// it, which needs no proving tools.
export function createNeedsProver(pending) {
    if (!pending || typeof pending !== "object") return true
    return String(pending.config || "").trim() === ""
}

// Whether any listed collection shows its Claim button.
export function anyShowsClaim(items, copiesKnown) {
    var list = Array.isArray(items) ? items : []
    for (var i = 0; i < list.length; i++) {
        if (showsClaim(list[i], copiesKnown)) return true
    }
    return false
}

// ── A claim already sent (0.8.0) ──
// collections_state's `sent_claims` ({config, job_id} each): the collections whose claim was sent
// and isn't seen on chain yet, which a new Claim would only follow. Following one reads its job
// (the core checks it on chain) and sends nothing, so it needs no proving tools: without them,
// their Claim follows that job instead of waiting.
export var SENT_CLAIM_LINE = "Your claim was sent but isn't on chain yet. Claim checks it; nothing is sent again."
export var SENT_CLAIM_CHECK_LINE = "Checking your claim on chain…"

// The sent claims of a collections_state reply (none when it names none).
export function sentClaimsFrom(res) {
    var list = res && Array.isArray(res.sent_claims) ? res.sent_claims : []
    var out = []
    for (var i = 0; i < list.length; i++) {
        var s = list[i]
        if (!s || typeof s !== "object") continue
        var config = stripPrefix(s.config)
        var job = String(s.job_id || "").trim()
        if (config !== "" && job !== "") out.push({ config: config, job_id: job })
    }
    return out
}

// The job of the claim of `config` that was sent and isn't seen on chain yet ("" when none).
export function sentClaimJob(sent, config) {
    var c = stripPrefix(config)
    var list = Array.isArray(sent) ? sent : []
    if (c === "") return ""
    for (var i = 0; i < list.length; i++) {
        if (list[i] && stripPrefix(list[i].config) === c) return String(list[i].job_id || "")
    }
    return ""
}

// `sent` without the claim of `config` (its job ended: it is no longer waiting for the chain).
export function withoutSentClaim(sent, config) {
    var c = stripPrefix(config)
    var list = Array.isArray(sent) ? sent : []
    var out = []
    for (var i = 0; i < list.length; i++) {
        if (list[i] && stripPrefix(list[i].config) !== c) out.push(list[i])
    }
    return out
}

// Whether the Claim (or the Try again) of collection `item` waits for the proving tools: they
// aren't ready and no claim of it was sent (one that was is followed instead).
export function claimWaitsForProver(item, proverWaiting, sent) {
    return proverWaiting === true && sentClaimJob(sent, item ? item.config : "") === ""
}

// Whether any listed collection shows a Claim button that waits for the proving tools.
export function anyClaimWaits(items, copiesKnown, proverWaiting, sent) {
    var list = Array.isArray(items) ? items : []
    for (var i = 0; i < list.length; i++) {
        if (showsClaim(list[i], copiesKnown) && claimWaitsForProver(list[i], proverWaiting, sent)) return true
    }
    return false
}

// A new collection while one is unfinished (the core says the same).
export const PENDING_CREATE_LINE = "Finish or discard the collection you started first."
// Shown after the first press of Discard.
export const DISCARD_WARNING_LINE = "Discarding drops this collection. What was already paid for (the test LEZ and any pictures stored) is not refunded."

// The picture a held copy shows: its own picture on a per-copy collection, else the collection's.
// A copy whose number isn't read yet asks for "#0": a per-copy list then shows no picture (never
// copy #1's), while a one-picture collection still shows its picture.
export function heldCopyUri(uri, copyNumber, recordsCopies) {
    var u = String(uri || "").trim()
    var n = Math.floor(Number(copyNumber) || 0)
    if (u === "" || recordsCopies !== true) return u
    return u + "#" + (n < 1 ? 0 : n)
}

// A ChunkTech picture or run record address as the core writes it.
var CID_RE = /^cid:\/\/[1-9A-HJ-NP-Za-km-z]{20,120}$/
// A run's time as the core writes it (m:ss.cc).
var RUN_TIME_RE = /^[0-9]{1,3}:[0-5][0-9][.][0-9][0-9]$/
// The most characters of a character's name (the core's NOTE_MAX_CHARACTER_CHARS).
export var MAX_CHARACTER_CHARS = 40

function numberText(v) {
    return String(v === undefined || v === null ? "" : v)
}

// ── Optional traits (0.8.2) ──

// A Completion copy's optional traits, in the order they show: in its note and in the referee's
// list (the core's NOTE_TRAITS). A new trait is one more line here and one in the core. `card`:
// the label it has on a collection view's card ("" for the value alone; absent: not on cards).
// `number`: a whole number from 1 to that, shown as "No. 42"; else plain text up to 48 characters.
export var MAX_TRAIT_CHARS = 48
export var NOTE_TRAITS = [
    { key: "scene", label: "Scene", card: "" },
    { key: "hat", label: "Hat", card: "Hat" },
    { key: "outfit", label: "Outfit", card: "Outfit" },
    { key: "no", label: "Picture", number: 100000 }
]

// Direction-changing characters (text that reads backwards), never shown.
var BIDI_RE = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g

// `s` cut to `max` characters, never inside a pair of UTF-16 halves.
function cutChars(s, max) {
    var out = ""
    var n = 0
    for (var i = 0; i < s.length && n < max; i++) {
        var c = s.charCodeAt(i)
        if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
            out += s.charAt(i) + s.charAt(i + 1)
            i++
        } else {
            out += s.charAt(i)
        }
        n++
    }
    return out
}

// ── A game NFT's labelled rows (note v2, 0.9.0) ──

// Most rows a copy shows, and the most characters of a row's label and value (as the core's).
export var NOTE_MAX_ROWS = 6
export var NOTE_MAX_ROW_LABEL_CHARS = 24
export var NOTE_MAX_ROW_VALUE_CHARS = 48

// Characters in `s`, a pair of UTF-16 halves counting as one.
function charCount(s) {
    var n = 0
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) i++
        n++
    }
    return n
}

// One row's text as the core checks it: control and direction characters gone, trimmed, then 1
// to `max` characters; longer text is not cut (the row is left out), so "" for a row that fails.
function rowText(v, max) {
    if (typeof v !== "string") return ""
    var out = ""
    for (var i = 0; i < v.length; i++) {
        var c = v.charCodeAt(i)
        if (c < 0x20 || (c >= 0x7f && c <= 0x9f)) continue
        out += v.charAt(i)
    }
    out = out.replace(BIDI_RE, "").trim()
    var n = charCount(out)
    return n >= 1 && n <= max ? out : ""
}

// A list as QML hands it over: a JS array, or (a Repeater's modelData) a list Qt converted,
// which has a length and indexes but isn't an Array to Array.isArray.
function isListLike(v) {
    return Array.isArray(v) || (v !== null && typeof v === "object" && typeof v.length === "number" && v.length >= 0)
}

// The rows `list` gives ([[label, value], …]) that read, the first NOTE_MAX_ROWS of them:
// [{label, value}]. A row that fails a check is left out on its own.
export function noteRows(list) {
    var out = []
    if (!isListLike(list)) return out
    for (var i = 0; i < list.length && out.length < NOTE_MAX_ROWS; i++) {
        var r = list[i]
        if (!isListLike(r) || r.length !== 2) continue
        var label = rowText(r[0], NOTE_MAX_ROW_LABEL_CHARS)
        var value = rowText(r[1], NOTE_MAX_ROW_VALUE_CHARS)
        if (label !== "" && value !== "") out.push({ label: label, value: value })
    }
    return out
}

// A card's line for rows: "Game 501 · Score 501 to 156 · Darts 9" ("" for none).
export function rowsLine(rows) {
    var list = Array.isArray(rows) ? rows : []
    var parts = []
    for (var i = 0; i < list.length; i++) {
        if (list[i] && list[i].label && list[i].value) parts.push(list[i].label + " " + list[i].value)
    }
    return parts.join(" · ")
}

// A held copy's rows (the core's `rows`), checked again.
export function copyRows(copy) {
    // What a copy was made from (0.10.0), as typed: at most 120 characters on chain.
    var prompt = rowText(copy && typeof copy === "object" ? copy.prompt : null, 120)
    if (prompt !== "") return [{ label: "Prompt", value: prompt }]
    return noteRows(copy && typeof copy === "object" ? copy.rows : null)
}

// The traits of `o` (a note or a referee's list entry) that read, in order: [{key, label, value,
// card}] with `value` as shown. A trait that is missing or fails a check is left out on its own.
export function noteTraits(o) {
    var out = []
    if (!o || typeof o !== "object") return out
    for (var i = 0; i < NOTE_TRAITS.length; i++) {
        var t = NOTE_TRAITS[i]
        var v = o[t.key]
        var text = ""
        if (t.number) {
            var digits = numberText(v)
            if ((typeof v === "string" || typeof v === "number") && /^[1-9][0-9]{0,8}$/.test(digits) && Number(digits) <= t.number) {
                text = "No. " + digits
            }
        } else if (typeof v === "string") {
            text = cutChars(cleanText(v.replace(BIDI_RE, ""), 0), MAX_TRAIT_CHARS).trim()
        }
        if (text !== "") out.push({ key: t.key, label: t.label, value: text, card: t.card })
    }
    return out
}

// A card's trait line: "Christmas Village · Hat Red · Outfit Pink" ("" for none).
export function traitCardLine(traits) {
    var list = Array.isArray(traits) ? traits : []
    var parts = []
    for (var i = 0; i < list.length; i++) {
        var t = list[i]
        if (!t || typeof t.card !== "string") continue
        parts.push(t.card === "" ? t.value : t.card + " " + t.value)
    }
    return parts.join(" · ")
}

// One trait's shown value in `traits` ("" when it isn't there).
export function traitValue(traits, key) {
    var list = Array.isArray(traits) ? traits : []
    for (var i = 0; i < list.length; i++) {
        if (list[i] && list[i].key === key) return list[i].value
    }
    return ""
}

// A Completion copy's note as the core read it (0.8.1: character, picture, score, time, lives
// lost, every number a string), or null when the copy has none or it failed a check. The run
// record (`replay`) and the time in ms are kept when they are well formed, "" otherwise.
function completionNote(copy) {
    var n = copy && copy.completion
    if (!n || typeof n !== "object") return null
    var character = cleanText(n.character, MAX_CHARACTER_CHARS)
    var score = numberText(n.score)
    var lost = numberText(n.lives_lost)
    var time = String(n.time || "")
    if (character === "" || !/^[0-9]{1,10}$/.test(score) || !/^[0-9]{1,6}$/.test(lost)
        || !RUN_TIME_RE.test(time)) return null
    var timeMs = numberText(n.time_ms)
    var replay = String(n.replay || "")
    return { character: character, score: score, time: time, lost: lost, picture: String(n.picture || ""),
        timeMs: /^[0-9]{1,8}$/.test(timeMs) ? timeMs : "", replay: CID_RE.test(replay) ? replay : "",
        traits: noteTraits(n) }
}

// The picture address of a copy that is drawn from its prompt: "draw://<module>/<prompt>", else "".
export function drawnPicture(copy) {
    var c = copy && typeof copy === "object" ? copy : {}
    var module = PROMPT_DRAWERS[stripPrefix(c.config)]
    var prompt = rowText(c.prompt, 120)
    return module && prompt !== "" ? "draw://" + module + "/" + prompt : ""
}

// The module and prompt of such an address, or null.
export function drawnFrom(uri) {
    var m = /^draw:\/\/([a-z_]{1,64})\/([\s\S]{1,120})$/.exec(String(uri || ""))
    return m ? { module: m[1], prompt: m[2] } : null
}

// A copy of a random collection (0.12.0; core 0.10.0): its piece's picture once it is drawn, and
// the collection's until then.
export function pieceUri(uri, row) {
    var n = row === null || row === undefined || row === "" ? -1 : Number(row)
    return n >= 0 && n === Math.floor(n) ? String(uri) + "#row=" + n : String(uri)
}

// Whether a copy of a random collection isn't drawn yet.
export function waitsForDraw(copy) {
    var c = copy || {}
    return c.random === true && (c.row === null || c.row === undefined)
}

// The chain's answer about which piece it is isn't there yet, or didn't come (0.12.2): it may be
// drawn long since.
export var READING_LINE = "Reading the chain…"
export var UNREACHABLE_LINE = "The network can't be reached just now. Your NFT is safe."
function drawState(copy) { return waitsForDraw(copy) ? String(copy.draw || "") : "" }
export var DRAWING_LINE = "Your mint is on chain. Making sure it stays there before yours is shown: usually about 3 minutes. It shows here by itself."
export function waitLine(copy) {
    if (!waitsForDraw(copy)) return ""
    var s = drawState(copy)
    return s === "reading" ? READING_LINE : s === "unreachable" ? UNREACHABLE_LINE : DRAWING_LINE
}


// The one name of a random collection's piece, as the collection's own app says it: its own name,
// else "Skulls #128" (its place in the collection). Until it is drawn, the collection's name.
// The claim's number never stands beside it.
export function pieceTitle(copy) {
    var c = copy || {}
    if (waitsForDraw(c)) return cleanText(c.name, MAX_NAME_BYTES)
    var name = cleanText(c.piece, 120)
    return name !== "" ? name : cleanText(c.name, MAX_NAME_BYTES) + " #" + String(Number(c.row) + 1)
}

// "Minted 7th" ("" without a number).
export function mintedOrder(number) {
    var n = Math.floor(Number(number) || 0)
    if (n < 1) return ""
    var two = n % 100, one = n % 10
    return formatNumber(n) + (two >= 11 && two <= 13 ? "th" : one === 1 ? "st" : one === 2 ? "nd" : one === 3 ? "rd" : "th")
}

export function mintedRow(number, of) {
    var order = mintedOrder(number)
    return order === "" ? [] : [{ label: "Minted", value: order + (Number(of) > 1 ? " of " + formatNumber(of) : "") }]
}

// A piece's traits, from the `piece` its picture came with, with how many have each.
export function pieceRows(piece) {
    var p = piece && typeof piece === "object" ? piece : {}
    var rows = []
    var traits = Array.isArray(p.traits) ? p.traits : []
    for (var i = 0; i < traits.length && i < 64; i++) {
        var t = traits[i] || {}
        var share = cleanText(t.share, 40)
        rows.push({ label: cleanText(t.name, 120), value: cleanText(t.value, 120) + (share !== "" ? " (" + share + ")" : "") })
    }
    return rows
}

// What a drawing module answered, as recordCidArt takes a picture, or null.
export function drawnPixels(res) {
    var v = res && res.success === true ? res.value : null
    if (!v || typeof v.pixels !== "string") return null
    var w = Number(v.width), h = Number(v.height)
    return w >= 1 && w <= 256 && h >= 1 && h <= 256 ? { width: w, height: h, rgba_b64: v.pixels } : null
}

// The picture a held copy shows (0.8.1): a Completion copy's own picture from its note (a 384 ×
// 384 picture on ChunkTech), else as heldCopyUri says. A copy with no readable note shows its
// collection's picture.
export function heldCopyPicture(copy) {
    var c = copy || {}
    var drawn = drawnPicture(c)
    if (drawn !== "") return drawn
    // A "?" card until it is drawn (0.12.2): the cover shows pieces that the person doesn't get.
    if (c.random === true) return waitsForDraw(c) ? "" : pieceUri(c.uri, c.row)
    var note = completionNote(c)
    if (note && CID_RE.test(note.picture)) return note.picture
    return heldCopyUri(c.uri, c.copy_number, c.records_copies)
}

// Whether a held copy's picture is its note's own (pixel art, drawn crisp in the item view).
export function heldCopyHasNotePicture(copy) {
    var note = completionNote(copy)
    return note !== null && CID_RE.test(note.picture)
}

// The game lines under a Completion copy's picture (0.8.1): "Elf · Score 9,970 · Time 8:32.25 ·
// 0 lives lost". "" when it has no readable note.
export function completionLine(copy) {
    var note = completionNote(copy)
    if (!note) return rowsLine(copyRows(copy))
    var lost = Number(note.lost)
    return note.character + " · Score " + formatNumber(note.score) + " · Time " + note.time
        + " · " + formatNumber(lost) + (lost === 1 ? " life lost" : " lives lost")
}

// ── Item and collection views (0.8.1) ──

// The run on a card: "Score 9,840 · 8:41.62" ("" when it has no readable note); a game NFT's
// rows (0.9.0): "Game 501 · Score 501 to 156 · Darts 9".
export function completionShortLine(copy) {
    if (waitsForDraw(copy)) return drawState(copy) === "reading" ? READING_LINE : "Making sure your mint stays…"
    if (copy && copy.random === true) return "Minted " + mintedOrder(copy.copy_number)
    var made = copyRows(copy)
    if (made.length === 1 && made[0].label === "Prompt") return "“" + made[0].value + "”"
    var note = completionNote(copy)
    if (note) return runShortLine(note.score, note.time)
    return rowsLine(copyRows(copy))
}

// The traits on a card in Your copies (0.8.2): "Christmas Village · Hat Red" ("" when the copy
// gives none, or has no readable note).
export function completionTraitLine(copy) {
    var note = completionNote(copy)
    return note ? traitCardLine(note.traits) : ""
}

function runShortLine(score, time) {
    return "Score " + formatNumber(score) + " · " + time
}

// "Santa Run Completion · #1" ("· #N" only once its number is known).
export function copyTitle(copy) {
    var c = copy || {}
    if (c.random === true) return pieceTitle(c)
    var n = Math.floor(Number(c.copy_number) || 0)
    return cleanText(c.name, MAX_NAME_BYTES) + (n > 0 ? " · #" + n : "")
}

// The held copy in `copies` whose holding is `holding`, or null.
export function findHeldCopy(copies, holding) {
    var h = stripPrefix(holding)
    var list = Array.isArray(copies) ? copies : []
    if (h === "") return null
    for (var i = 0; i < list.length; i++) {
        if (list[i] && stripPrefix(list[i].holding) === h) return list[i]
    }
    return null
}

// The listed collection whose config is `config` (from mergeCollectionsList), or null.
export function findCollection(items, config) {
    var c = stripPrefix(config)
    var list = Array.isArray(items) ? items : []
    if (c === "") return null
    for (var i = 0; i < list.length; i++) {
        if (list[i] && list[i].config === c) return list[i]
    }
    return null
}

// The held copies of the collection `config`, in their order.
export function heldInCollection(copies, config) {
    var c = stripPrefix(config)
    var list = Array.isArray(copies) ? copies : []
    var out = []
    for (var i = 0; i < list.length; i++) {
        if (c !== "" && list[i] && stripPrefix(list[i].config) === c) out.push(list[i])
    }
    return out
}

// The note picture's own side: the item view draws it at that or half of it (pixel art scaled
// by whole steps only).
export var NOTE_PICTURE_SIDE = 384

// The side to draw a note picture at in `avail` px: 384, or 192 when that doesn't fit.
export function notePictureSide(avail) {
    return Number(avail) >= NOTE_PICTURE_SIDE ? NOTE_PICTURE_SIDE : NOTE_PICTURE_SIDE / 2
}

export var OWN_PICTURE_LINE = "This copy's own picture: each copy of this collection has its own."
export var UNCHECKED_LINE = "Could not be checked just now. Press Refresh to try again."

// One held copy as the item view shows it: its title, its picture (and whether it is the note's
// pixel art), its run's labelled values, the Details fold's ids and "Printed in block N".
// `pixels` is its picture as it was read: a random collection's piece comes with its traits.
export function copyView(copy, pixels) {
    if (!copy || typeof copy !== "object") return null
    var note = completionNote(copy)
    var values = []
    if (note) {
        var lost = Number(note.lost)
        values = [{ label: "Character", value: note.character }]
        // Its traits (0.8.2) after the character: only those it gives.
        for (var t = 0; t < note.traits.length; t++) values.push({ label: note.traits[t].label, value: note.traits[t].value })
        values = values.concat([
            { label: "Score", value: formatNumber(note.score) },
            { label: "Time", value: note.time },
            { label: "Lives lost", value: formatNumber(lost) }
        ])
    } else if (copy.random === true) {
        if (!waitsForDraw(copy)) values = mintedRow(copy.copy_number, pixels && pixels.piece ? pixels.piece.of : 0).concat(pieceRows(pixels ? pixels.piece : null))
    } else {
        // A game NFT's labelled rows (0.9.0), in the note's order.
        values = copyRows(copy)
    }
    var block = Math.floor(Number(copy.block) || 0)
    return {
        title: copyTitle(copy),
        picture: heldCopyPicture(copy),
        notePicture: heldCopyHasNotePicture(copy),
        values: values,
        hasRows: !note && values.length > 0,
        holding: isValidBase58Id(copy.holding) ? stripPrefix(copy.holding) : "",
        definition: isValidBase58Id(copy.definition) ? stripPrefix(copy.definition) : "",
        replay: note ? note.replay : "",
        blockLine: block > 0 ? "Printed in block " + formatNumber(block) : "",
        unchecked: copy.unchecked === true,
        drawing: waitsForDraw(copy),
        waitLine: waitLine(copy)
    }
}

// A held copy whose "Printed in block N" is still on its way (0.9.0): the referee printed it, it
// has no block yet, and the core is still looking for one on chain in the background
// (block_pending, from the core's held-copies view).
// A copy that isn't drawn yet waits the same way.
export function copyWaitsForBlock(copy) {
    if (waitsForDraw(copy)) return true
    // A block that isn't final can still be replaced, and its pieces are drawn again then (0.12.2).
    if (copy && copy.random === true && copy.settled === false) return true
    return !!copy && typeof copy === "object" && copy.block_pending === true && Math.floor(Number(copy.block) || 0) <= 0
}

export function anyCopyWaitsForBlock(copies) {
    var list = Array.isArray(copies) ? copies : []
    for (var i = 0; i < list.length; i++) if (copyWaitsForBlock(list[i])) return true
    return false
}

// While a copy waits for its block, the held copies are listed again, quietly, this often, for
// at most this long after the full list (a landing's, Collections opening, Refresh) that last
// showed one waiting.
export var BLOCK_POLL_MS = 15000
// While the core is reading which piece a copy is, it is asked again soon (0.12.2).
export var READING_POLL_MS = 2000
export function blockPollEvery(copies) {
    var list = Array.isArray(copies) ? copies : []
    for (var i = 0; i < list.length; i++) if (list[i] && (list[i].rereading === true || drawState(list[i]) === "reading")) return READING_POLL_MS
    return BLOCK_POLL_MS
}
export var BLOCK_POLL_FOR_MS = 3 * 60 * 1000

// Whether a held-copies read is due on this tick: asked since `sinceMs` (0: not asked), within
// BLOCK_POLL_FOR_MS of it, and a copy still waits for its block.
// A claim waits for three more blocks, and the testnet stalls for minutes at times (0.12.2).
export var DRAW_POLL_FOR_MS = 20 * 60 * 1000
export function blockPollDue(copies, sinceMs, nowMs) {
    var since = Number(sinceMs) || 0
    if (since > 0 && Number(nowMs) - since < DRAW_POLL_FOR_MS && Array.isArray(copies) && copies.some(waitsForDraw)) return true
    return since > 0 && Number(nowMs) - since < BLOCK_POLL_FOR_MS && anyCopyWaitsForBlock(copies)
}

// What a collection view's "Printed copies" shows: the referee's list ("completion"), every
// copy's own picture ("percopy"), or your copies and the count ("other").
export function collectionViewKind(item, isList) {
    if (!item || typeof item !== "object") return ""
    if (item.finisher && (item.finisher.completion === true || item.finisher.noted === true)) return "completion"
    if (item.recordsCopies === true && isList === true) return "percopy"
    return "other"
}

// "You hold copy #3", "You hold copies #1 and #4", or that you hold none yet.
export function holdsLine(held) {
    var list = Array.isArray(held) ? held : []
    if (list.length === 0) return "You hold no copy of this collection yet."
    if (list[0] && list[0].random === true) {
        var drawn = list.filter(function(c) { return !waitsForDraw(c) }).slice(0, 6).map(pieceTitle)
        return "You hold " + (drawn.length === list.length ? drawn.join(", ") : formatNumber(list.length) + (list.length === 1 ? " copy" : " copies"))
    }
    var nums = []
    for (var i = 0; i < list.length; i++) {
        var n = Math.floor(Number(list[i] && list[i].copy_number) || 0)
        if (n > 0) nums.push("#" + n)
    }
    if (nums.length === 0) return list.length === 1 ? "You hold a copy" : "You hold " + formatNumber(list.length) + " copies"
    if (nums.length === 1) return "You hold copy " + nums[0]
    return "You hold copies " + nums.slice(0, nums.length - 1).join(", ") + " and " + nums[nums.length - 1]
}

// How many cards a collection view shows at first, and adds on "Show more" (each card's picture
// is one core call: they load one at a time, for shown cards only).
export var COPIES_PAGE = 12

export var REFEREE_LIST_LINE = "From the referee's list of printed copies. A copy can change hands, so each shows the account it was printed to."
export var COPIES_LOADING_LINE = "Reading the referee's list of printed copies…"
export var COPIES_NONE_LINE = "The referee doesn't list this collection's printed copies yet, so only your own copies show."
export var COPIES_FAILED_LINE = "The full list of printed copies couldn't be read just now, so only your own copies show. Press Refresh to try again."
export var COPIES_OTHER_LIST_LINE = "The referee's list was for another collection, so it isn't shown."
export var COPIES_NONE_HELD_LINE = "You hold no copy of this collection yet."

// The referee's list as the core answered the `finisher` op `copies` for `gameId`, checked again
// for the collection on screen (`definition`). Returns {state: "ok" | "none" | "failed", copies,
// printed, dropped, reason}: each copy {number, holding, character, picture, score, time,
// timeMs, lost, traits} with plain numbers. A copy that fails a check here is left out and
// counted (a trait that fails one is left out alone, 0.8.2).
export function printedCopiesFrom(res, gameId, definition) {
    var game = String(gameId || "").trim().toLowerCase()
    var out = { state: "failed", gameId: game, copies: [], printed: 0, dropped: 0, reason: "" }
    var r = res && typeof res === "object" ? res : null
    if (r && r.ok === true && r.none === true) {
        out.state = "none"
        return out
    }
    if (!r || r.ok !== true || !Array.isArray(r.copies)) {
        out.reason = noAnswer(r) ? "" : cleanText(String(r.message || r.error || ""), 220)
        return out
    }
    if (String(r.game_id || "").toLowerCase() !== game || stripPrefix(r.collection) === ""
        || stripPrefix(r.collection) !== stripPrefix(definition)) {
        out.reason = COPIES_OTHER_LIST_LINE
        return out
    }
    var seenNumber = {}
    var seenHolding = {}
    var dropped = Math.max(0, Math.floor(Number(r.dropped) || 0))
    var printed = /^[0-9]{1,10}$/.test(numberText(r.printed)) ? Number(r.printed) : 0
    for (var i = 0; i < r.copies.length && i < MAX_PER_COPY_PICTURES; i++) {
        var c = r.copies[i]
        var ok = c && typeof c === "object"
        var number = ok ? numberText(c.number) : ""
        var holding = ok ? String(c.holding || "") : ""
        var block = ok ? listedBlock(c.block) : 0
        // A game NFT's copy (list version 2, 0.9.0): its number, holding and labelled rows.
        if (ok && c.rows !== undefined) {
            var rows = noteRows(c.rows)
            if (!/^[1-9][0-9]{0,9}$/.test(number) || !isValidBase58Id(holding) || holding !== stripPrefix(holding)
                || rows.length === 0 || seenNumber[number] || seenHolding[holding]) {
                dropped += 1
                continue
            }
            seenNumber[number] = true
            seenHolding[holding] = true
            out.copies.push({ number: Number(number), holding: holding, rows: rows, block: block,
                character: "", picture: "", score: 0, time: "", timeMs: 0, lost: 0, traits: [] })
            continue
        }
        var character = ok ? cleanText(c.character, MAX_CHARACTER_CHARS) : ""
        var score = ok ? numberText(c.score) : ""
        var timeMs = ok ? numberText(c.time_ms) : ""
        var lost = ok ? numberText(c.lives_lost) : ""
        if (!ok || !/^[1-9][0-9]{0,9}$/.test(number) || !isValidBase58Id(holding) || holding !== stripPrefix(holding)
            || character === "" || !CID_RE.test(String(c.picture || "")) || !/^[0-9]{1,10}$/.test(score)
            || !RUN_TIME_RE.test(String(c.time || "")) || !/^[0-9]{1,8}$/.test(timeMs) || !/^[0-9]{1,6}$/.test(lost)
            || seenNumber[number] || seenHolding[holding]) {
            dropped += 1
            continue
        }
        seenNumber[number] = true
        seenHolding[holding] = true
        out.copies.push({ number: Number(number), holding: holding, character: character, picture: String(c.picture),
            score: Number(score), time: String(c.time), timeMs: Number(timeMs), lost: Number(lost), traits: noteTraits(c),
            rows: [], block: block })
    }
    dropped += Math.max(0, r.copies.length - MAX_PER_COPY_PICTURES)
    out.state = "ok"
    out.printed = Math.max(printed, out.copies.length)
    out.dropped = dropped
    return out
}

// A list entry's `block` (0.9.0): the block the referee saw it printed in, a whole number from
// 1 up to the core's cap, as a string; 0 when it gives none or one that fails.
export var MAX_LISTED_BLOCK = 1000000000000
function listedBlock(v) {
    var d = numberText(v)
    if ((typeof v !== "string" && typeof v !== "number") || !/^[1-9][0-9]{0,12}$/.test(d)) return 0
    var n = Number(d)
    return n <= MAX_LISTED_BLOCK ? n : 0
}

export var COPY_SORTS = ["score", "time", "number", "scene"]
export var COPY_SORT_LABELS = { score: "Score", time: "Time", number: "Number", scene: "Scene" }

// The sorts a list offers: "Scene" (0.8.2) only when one of its copies gives a scene.
export function copySortsFor(copies) {
    var list = Array.isArray(copies) ? copies : []
    // A list of game NFT copies with rows (0.9.0) has no score or time to sort by.
    for (var j = 0; j < list.length; j++) {
        if (list[j] && Array.isArray(list[j].rows) && list[j].rows.length > 0) return ["number"]
    }
    for (var i = 0; i < list.length; i++) {
        if (list[i] && traitValue(list[i].traits, "scene") !== "") return COPY_SORTS
    }
    return COPY_SORTS.slice(0, 3)
}

// The sort a list is shown in: the one asked for when the list offers it, else its first (a list
// of copies with rows, 0.9.0, sorts by number only).
export function shownSort(sort, copies) {
    var offered = copySortsFor(copies)
    return offered.indexOf(String(sort)) >= 0 ? String(sort) : offered[0]
}

// A total order: by the sort asked for (score high first, time fastest first, scene A to Z with
// copies that give none last), then by copy number, then by holding. No two copies tie, so the
// order never depends on the sort's engine.
function compareCopies(a, b, sort) {
    if (sort === "score" && a.score !== b.score) return a.score > b.score ? -1 : 1
    if (sort === "time" && a.timeMs !== b.timeMs) return a.timeMs < b.timeMs ? -1 : 1
    if (sort === "scene") {
        var sa = traitValue(a.traits, "scene").toLowerCase()
        var sb = traitValue(b.traits, "scene").toLowerCase()
        if (sa !== sb) {
            if (sa === "" || sb === "") return sa === "" ? 1 : -1
            return sa < sb ? -1 : 1
        }
    }
    if (a.number !== b.number) return a.number < b.number ? -1 : 1
    return a.holding < b.holding ? -1 : (a.holding > b.holding ? 1 : 0)
}

// A sorted copy of `list` (a stable bottom-up merge sort: Qt 6.9's Array.sort isn't stable).
export function sortedCopies(list, sort) {
    var s = COPY_SORTS.indexOf(String(sort)) >= 0 ? String(sort) : "score"
    var a = Array.isArray(list) ? list.slice() : []
    var n = a.length
    var b = new Array(n)
    for (var width = 1; width < n; width *= 2) {
        for (var lo = 0; lo < n; lo += 2 * width) {
            var mid = Math.min(lo + width, n)
            var hi = Math.min(lo + 2 * width, n)
            var l = lo
            var r = mid
            var k = lo
            while (l < mid && r < hi) b[k++] = compareCopies(a[r], a[l], s) < 0 ? a[r++] : a[l++]
            while (l < mid) b[k++] = a[l++]
            while (r < hi) b[k++] = a[r++]
        }
        var t = a
        a = b
        b = t
    }
    return a
}

function holdingSet(copies) {
    var set = {}
    var list = Array.isArray(copies) ? copies : []
    for (var i = 0; i < list.length; i++) {
        var h = list[i] ? stripPrefix(list[i].holding) : ""
        if (h !== "") set[h] = true
    }
    return set
}

// The referee's printed copies as cards, sorted, the first `shown` of them: "#4", the
// character, "Score 9,840 · 8:41.62", "Printed to AbCdEf…wxyz" (never "owner": a copy can change
// hands and the list doesn't know; `account` is the short id alone, for a card's own line), and
// whether one of your held copies has that holding.
// A copy with rows (0.9.0) shows `picture`, its collection's picture (copies of a game NFT
// collection share it).
export function printedCopyCards(copies, sort, heldCopies, shown, picture) {
    var sorted = sortedCopies(copies, sort)
    var yours = holdingSet(heldCopies)
    var max = Math.max(0, Math.floor(Number(shown) || 0))
    var out = []
    for (var i = 0; i < sorted.length && i < max; i++) {
        var c = sorted[i]
        // A copy with rows (0.9.0): its rows are its run line, and it has no picture of its own.
        var hasRows = Array.isArray(c.rows) && c.rows.length > 0
        out.push({ key: "p" + c.number, number: c.number, numberLine: "#" + c.number, character: c.character,
            traitLine: traitCardLine(c.traits), runLine: hasRows ? rowsLine(c.rows) : runShortLine(c.score, c.time),
            printedTo: "Printed to " + shortAccount(c.holding), account: shortAccount(c.holding),
            picture: hasRows ? String(picture || "") : c.picture, yours: yours[c.holding] === true, holding: yours[c.holding] === true ? c.holding : "",
            status: "", printed: true })
    }
    return out
}

// Your own copies of the collection `config` as cards (when the referee's list isn't there).
export function ownCopyCards(heldCopies, config) {
    var held = heldInCollection(heldCopies, config)
    var out = []
    for (var i = 0; i < held.length; i++) {
        var c = held[i]
        var n = Math.floor(Number(c.copy_number) || 0)
        var note = completionNote(c)
        out.push({ key: "h" + stripPrefix(c.holding), number: n, numberLine: c.random === true ? pieceTitle(c) : n > 0 ? "#" + n : "Your copy",
            character: note ? note.character : "", traitLine: note ? traitCardLine(note.traits) : "",
            runLine: c.random === true ? completionShortLine(c) : note ? runShortLine(note.score, note.time) : rowsLine(copyRows(c)),
            printedTo: "", account: "", picture: heldCopyPicture(c), yours: true, holding: stripPrefix(c.holding),
            status: c.unchecked === true ? UNCHECKED_LINE : "", printed: true })
    }
    return out
}

// A one-picture-per-copy collection's copies #1..#`count` as cards (the first `shown`): each
// with its own picture (uri#N) and whether it is printed yet (numbers up to `item.minted`).
export function perCopyCards(item, count, heldCopies, shown) {
    if (!item || typeof item !== "object") return []
    var total = Math.min(MAX_PER_COPY_PICTURES, Math.max(0, Math.floor(Number(count) || 0)))
    var max = Math.min(total, Math.max(0, Math.floor(Number(shown) || 0)))
    var minted = Math.max(0, Math.floor(Number(item.minted) || 0))
    var mine = {}
    var held = heldInCollection(heldCopies, item.config)
    for (var h = 0; h < held.length; h++) {
        var hn = Math.floor(Number(held[h].copy_number) || 0)
        if (hn > 0) mine[hn] = stripPrefix(held[h].holding)
    }
    var out = []
    for (var n = 1; n <= max; n++) {
        var printed = n <= minted
        out.push({ key: "c" + n, number: n, numberLine: "#" + n, character: "", traitLine: "", runLine: "", printedTo: "", account: "",
            picture: heldCopyUri(item.uri, n, true), yours: !!mine[n], holding: mine[n] || "",
            status: printed ? "Printed" : "Not printed yet", printed: printed })
    }
    return out
}

// "Show 12 more (24 of 104 shown)" under a grid that has more to show, else "".
export function showMoreLine(shown, total) {
    var s = Math.max(0, Math.floor(Number(shown) || 0))
    var t = Math.max(0, Math.floor(Number(total) || 0))
    if (s >= t) return ""
    return "Show " + formatNumber(Math.min(COPIES_PAGE, t - s)) + " more (" + formatNumber(s) + " of " + formatNumber(t) + " shown)"
}

// "1 entry of the referee's list couldn't be read and is left out." ("" for none).
export function droppedLine(dropped) {
    var n = Math.max(0, Math.floor(Number(dropped) || 0))
    if (n === 0) return ""
    return formatNumber(n) + (n === 1 ? " entry of the referee's list couldn't be read and is left out." : " entries of the referee's list couldn't be read and are left out.")
}

// The views' stub screens (0.8.1): Your copies as a grid, the item view of a Completion and of
// a Finisher copy, and the collection view of a Completion collection (the referee's list), a
// per-copy collection, a Completion collection whose list can't be read, and a plain one; and
// (0.8.2) the grid, the item view and the collection view with animated pictures and traits.
export var VIEW_STUB_MODES = ["copies-grid", "copy-view", "copy-view-finisher", "collection-view-completion",
    "collection-view-percopy", "collection-view-nolist", "collection-view-other",
    "copies-grid-anim", "copy-view-anim", "collection-view-anim",
    "copies-grid-rows", "copy-view-rows", "collection-view-rows",
    "copies-random", "copy-view-random", "copy-view-drawing",
    "copy-send", "copy-send-refused", "copy-send-confirm", "copy-send-short", "copy-sending", "copy-sent"]

export function isViewStubMode(mode) {
    return VIEW_STUB_MODES.indexOf(String(mode || "")) >= 0
}

export function validateAddForm(opts) {
    var o = opts || {}
    var nameCheck = validateCollectionName(o.name)
    var copiesCheck = validateCopies(o.copies)
    var mode = o.pictureMode === "cid" ? "cid" : (o.pictureMode === "files" ? "files" : "file")
    var pictureError = ""
    if (mode === "files") {
        var count = Math.floor(Number(o.pictureCount) || 0)
        if (count === 0) {
            pictureError = "Choose one picture per copy."
        } else if (count > MAX_PER_COPY_PICTURES) {
            pictureError = "One picture per copy works for up to " + formatNumber(MAX_PER_COPY_PICTURES) + " copies."
        } else if (copiesCheck.ok && count !== copiesCheck.copies) {
            pictureError = "You chose " + formatNumber(count) + " pictures for " + formatNumber(copiesCheck.copies)
                + " copies. Choose one picture per copy."
        } else if (o.picturesChecking) {
            pictureError = "Checking the pictures…"
        } else if (o.picturesError) {
            pictureError = String(o.picturesError)
        } else if (!o.picturesReady) {
            pictureError = "Choose valid pictures (each at most 256 KiB stored and 2048 px a side)."
        } else if (o.costShort) {
            pictureError = String(o.costLine || "Your Pioneers account can't pay for the pictures past the faucet's share.")
        }
    } else if (mode === "cid") {
        var cidCheck = validateCidInput(o.pastedCid)
        if (!cidCheck.ok) {
            pictureError = cidCheck.error
        } else if (o.cidChecking) {
            pictureError = "Checking the picture on chain…"
        } else if (o.cidError) {
            pictureError = String(o.cidError)
        } else if (!o.cidVerified || cidCheck.name) {
            pictureError = "Press Check picture before adding."
        }
    } else {
        if (String(o.picturePath || "").trim() === "") {
            pictureError = "Choose a PNG, JPEG, GIF, or WebP picture."
        } else if (o.pictureError) {
            pictureError = String(o.pictureError)
        } else if (!o.pictureReady) {
            pictureError = "Choose a valid picture (at most 1 MiB stored and 2048 px a side)."
        }
    }
    var ok = nameCheck.ok && copiesCheck.ok && pictureError === ""
    var error = !nameCheck.ok ? nameCheck.error : (!copiesCheck.ok ? copiesCheck.error : pictureError)
    return {
        ok: ok,
        error: error,
        nameCheck: nameCheck,
        copiesCheck: copiesCheck,
        pictureError: pictureError
    }
}

export function isValidBase58Id(raw) {
    var s = stripPrefix(raw)
    return s.length >= 32 && s.length <= 44 && /^[1-9A-HJ-NP-Za-km-z]+$/.test(s)
}

export function copiesCountLine(minted, totalCopies) {
    var taken = Math.max(0, Math.floor(Number(minted) || 0))
    var total = Math.max(0, Math.floor(Number(totalCopies) || 0))
    if (total > 0 && taken >= total) {
        return formatNumber(taken) + " / " + formatNumber(total) + " · " + SOLD_OUT_LINE
    }
    return formatNumber(taken) + " / " + formatNumber(total) + " taken"
}

// A collection printed by its minter (mint v3) has no "taken" count to fill: how many so far.
export function printedLine(minted) {
    var n = Math.max(0, Math.floor(Number(minted) || 0))
    return formatNumber(n) + " printed so far"
}

// `words`: the collection's own description. One that never names LNS Browser is for another
// app's game, so nothing here sends people to LNS Browser for it.
function finisherOf(raw, words) {
    if (!raw || typeof raw !== "object") return null
    var gameId = String(raw.game_id || "").trim().toLowerCase()
    if (!/^[0-9a-f]{32}$/.test(gameId)) return null
    var info = {
        gameId: gameId,
        name: cleanText(raw.name, 64),
        title: cleanText(raw.title, 64) || cleanText(raw.name, 64)
    }
    // A game's Completion collection (0.8.1): earned by a run with no Continue.
    if (raw.completion === true) info.completion = true
    // 0.9.0: a Finisher collection whose copies have labelled rows (mint v4), a game that needs a
    // newer Logos Pioneers to claim, and a game's earlier Finisher collection (shown because
    // this wallet holds a copy).
    if (raw.noted === true) info.noted = true
    if (raw.update_needed === true) info.updateNeeded = true
    if (raw.earlier === true) info.earlier = true
    var said = String(words || "")
    if (said !== "" && !/LNS Browser|lns:\/\//i.test(said)) info.elsewhere = true
    return info
}

export function mergeCollectionsList(rawList, heldCopies, ownActor) {
    var list = Array.isArray(rawList) ? rawList : []
    var heldArr = Array.isArray(heldCopies) ? heldCopies : []
    var heldByConfig = {}
    for (var h = 0; h < heldArr.length; h++) {
        var rec = heldArr[h]
        if (rec && rec.config && isValidBase58Id(rec.config)) {
            heldByConfig[stripPrefix(rec.config)] = rec
        }
    }
    var ownBare = stripPrefix(ownActor)
    var seen = {}
    var out = []
    var dropped = 0
    for (var i = 0; i < list.length; i++) {
        if (out.length >= MAX_COLLECTIONS) {
            dropped += 1
            continue
        }
        var item = list[i]
        if (!item || typeof item !== "object") {
            dropped += 1
            continue
        }
        var cfg = stripPrefix(item.config)
        var def = stripPrefix(item.definition)
        var creator = stripPrefix(item.creator)
        var name = cleanText(item.name, MAX_NAME_BYTES)
        var copies = Math.floor(Number(item.copies) || 0)
        var minted = Math.max(0, Math.floor(Number(item.minted) || 0))
        var minter = isValidBase58Id(item.minter) ? stripPrefix(item.minter) : ""
        var cap = minter !== "" ? MAX_MINTER_COPIES : MAX_COPIES
        if (!isValidBase58Id(cfg) || !isValidBase58Id(creator) || name === "" || copies < 1 || copies > cap) {
            dropped += 1
            continue
        }
        if (seen[cfg]) {
            dropped += 1
            continue
        }
        seen[cfg] = true
        var held = heldByConfig[cfg] || null
        var soldOut = item.sold_out === true || minted >= copies
        var isYours = ownBare !== "" && creator === ownBare
        out.push({
            config: cfg,
            definition: def,
            creator: creator,
            name: name,
            uri: cleanText(item.uri, MAX_URI_BYTES),
            copies: copies,
            minted: minted,
            soldOut: soldOut,
            listedAt: cleanText(item.listed_at || item.listedAt || "", 40),
            isYours: isYours,
            heldCopy: held,
            // 0 = not known (a claim that landed after the app stopped waiting).
            heldCopyNumber: held && held.random !== true ? Math.max(0, Math.floor(Number(held.copy_number || held.copyNumber || 0))) : 0,
            // Mint v2: copies have numbers on chain and may each have their own picture.
            recordsCopies: item.records_copies === true,
            copiesLine: minter !== "" ? printedLine(minted) : copiesCountLine(minted, copies),
            // Mint v3: only the minter claims (no Claim button); a Finisher collection names
            // its game.
            minter: minter,
            description: cleanText(item.description, MAX_DESCRIPTION_BYTES),
            finisher: finisherOf(item.finisher, item.description)
        })
    }
    return { items: out, dropped: dropped }
}

// No answer from the core: Basecamp's own time limit passed (or the reply was empty). The call may
// still run. Anything else with an error is a refusal.
export function noAnswer(res) {
    if (!res || typeof res !== "object") return true
    return res.ok !== true && /^\s*(timeout|timed out)\.?\s*$/i.test(String(res.error || ""))
}

// An app's name as people know it, for the module names Basecamp hands over; else what it gave.
var APP_TITLES = { "zombies_ui": "Zombies", "lns_browser": "LNS Browser" }
export function appTitle(requester) {
    var r = String(requester || "")
    return Object.prototype.hasOwnProperty.call(APP_TITLES, r) ? APP_TITLES[r] : r
}

// The core's own words for a failed call, or `fallback` when it gave none.
export function replyError(res, fallback) {
    if (noAnswer(res) || !res.error) return fallback
    // The core's words for a picture of the wrong size, said the way a person would (0.10.8).
    var size = /(?:Image|PNG) dimensions \(([0-9]+)x([0-9]+)\) are outside allowed bounds \(1\.\.=([0-9]+)\)\./.exec(String(res.error))
    if (size) return "That picture is " + formatNumber(size[1]) + " × " + formatNumber(size[2]) + " px. Choose one of at most "
        + formatNumber(size[3]) + " px a side."
    return cleanText(String(res.error), 220)
}

// ── A `start` that got no answer: it may still run once the core is free ──

export var LOST_START_ASK_MS = 3000
export var LOST_START_LIMIT_MS = 5 * 60 * 1000
export var LOST_CLAIM_LINE = "Basecamp is busy. Checking whether your claim started…"
export var LOST_CREATE_LINE = "Basecamp is busy. Checking whether adding the collection started…"
export var CLAIM_NOT_STARTED_LINE = "Basecamp was too busy to answer, so your claim may not have gone through. Press Refresh and check Your copies before you try again."
export var CREATE_NOT_STARTED_LINE = "Basecamp was too busy to answer, so your collection may not have been added. Press Refresh and check the list below before you try again."
export var CREATE_UNFINISHED_LINE = "Adding the collection stopped before it finished. Press Resume to go on from there."

// The id of the job that lost start made, from a status reply ("" = not this one, or none).
export function lostStartJob(status, op, config) {
    var job = status && status.ok === true ? status.active_job : null
    if (!job || !job.id || job.op !== op) return ""
    var jobConfig = job.result && job.result.config ? stripPrefix(job.result.config) : ""
    if (config && jobConfig !== "" && jobConfig !== stripPrefix(config)) return ""
    return String(job.id)
}

// The user's own collection called `name` that was not among `before` (config → true).
export function newOwnCollection(items, name, before) {
    var want = cleanText(name, MAX_NAME_BYTES)
    for (var i = 0; i < items.length; i++) {
        if (items[i].isYours && items[i].name === want && !(before && before[items[i].config])) return items[i]
    }
    return null
}

export function listErrorLine(res) {
    // The list comes from the faucet's address: nobody asked the faucet for anything here.
    if (res && res.unreachable === true || /^Could not reach the faucet/.test(String((res && res.error) || "")))
        return "Can't reach the list of collections just now. Check your connection, then press Refresh."
    return replyError(res, "Could not load collections right now. Press Refresh to try again.")
}

// The collections to show when `unreachable` of the listed ones could not be read this time: the
// ones already on screen stay, in their place. With none unreachable the new list stands.
export function keepUnreachable(shown, list, unreachable) {
    var next = Array.isArray(list) ? list : []
    var old = Array.isArray(shown) ? shown : []
    if (!(Number(unreachable) > 0) || old.length === 0) return next
    var byConfig = {}
    for (var i = 0; i < next.length; i++) {
        if (next[i] && next[i].config) byConfig[stripPrefix(next[i].config)] = next[i]
    }
    var out = []
    var used = {}
    for (var j = 0; j < old.length; j++) {
        var cfg = old[j] ? stripPrefix(old[j].config) : ""
        if (cfg === "" || used[cfg]) continue
        used[cfg] = true
        out.push(byConfig[cfg] || old[j])
    }
    for (var k = 0; k < next.length; k++) {
        if (next[k] && !used[stripPrefix(next[k].config)]) out.push(next[k])
    }
    return out
}

export function unreachableLine(count) {
    var n = Math.max(0, Math.floor(Number(count) || 0))
    if (n === 0) return ""
    return formatNumber(n) + (n === 1 ? " collection" : " collections") + " could not be checked. Press Refresh to try again."
}

// Claim shows only on a collection known not to be held: never before the copies were read once.
export function showsClaim(item, copiesKnown) {
    return !!item && copiesKnown === true && item.heldCopy === null && !item.soldOut
        && !(typeof item.minter === "string" && item.minter !== "")
}

export function heldLine(item) {
    if (!item || !item.heldCopy) return ""
    return (item.heldCopyNumber > 0 ? "You hold copy #" + String(item.heldCopyNumber) : "You hold a copy")
        + (item.heldCopy.unchecked === true ? " (not checked just now)" : "")
}

export function claimStatusLine(step, name, copyNumber, errText) {
    var st = String(step || "")
    var cleanName = cleanText(name, MAX_NAME_BYTES) || "this collection"
    if (st === "faucet") return "Asking the faucet…"
    if (st === "waiting") return "Waiting for the test LEZ…"
    if (st === "claiming") return "Claiming…"
    if (st === "done") {
        var n = Math.floor(Number(copyNumber) || 0)
        return n > 0 ? "You hold copy #" + n + " of " + cleanName + "." : "You hold a copy of " + cleanName + "."
    }
    if (st === "failed") return cleanText(errText, 220) || "Claim could not be completed."
    return ""
}

export function addStatusLine(step, name, errText) {
    var st = String(step || "")
    var cleanName = cleanText(name, MAX_NAME_BYTES) || "Your collection"
    if (st === "checking_cid") return "Checking the picture on chain…"
    if (st === "faucet") return "Asking the faucet…"
    if (st === "waiting") return "Waiting for the test LEZ…"
    if (st === "upload") return "Storing the picture…"
    if (st === "init") return "Creating the collection…"
    if (st === "list") return "Listing it…"
    if (st === "done") return cleanName + " is now listed."
    if (st === "failed") return cleanText(errText, 220) || "Could not add the collection."
    return ""
}

export function resumeCreateSummary(pending) {
    if (!pending || typeof pending !== "object") return ""
    var name = cleanText(pending.name, MAX_NAME_BYTES) || "your collection"
    var step = String(pending.step || "faucet")
    if (step === "upload") {
        return "Unfinished collection \"" + name + "\" — continue from storing the picture."
    }
    if (step === "init") {
        return "Unfinished collection \"" + name + "\" — picture is stored; continue from creating the collection."
    }
    if (step === "list") {
        return "Unfinished collection \"" + name + "\" — collection is on chain; continue from listing it."
    }
    return "Unfinished collection \"" + name + "\" — continue where you left off."
}

var B64_LUT = (function() {
    var lut = new Int16Array(128)
    for (var k = 0; k < 128; k++) lut[k] = -1
    var t = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    for (var j = 0; j < 64; j++) lut[t.charCodeAt(j)] = j
    return lut
})()

function b64Digit(str, i) {
    if (i >= str.length) return -1
    var code = str.charCodeAt(i)
    return code < 128 ? B64_LUT[code] : -1
}

// Decodes base64 into a Uint8Array (a 512 px picture is ~1.4 MB of text: a lookup table and a
// typed array keep this to tens of milliseconds). Stops at the first character outside base64.
export function base64ToBytes(b64) {
    var str = String(b64 || "")
    if (/[^A-Za-z0-9+/=]/.test(str)) str = str.replace(/[^A-Za-z0-9+/=]/g, "")
    var out = new Uint8Array(Math.floor(str.length / 4) * 3 + 3)
    var o = 0
    for (var i = 0; i < str.length; i += 4) {
        var c0 = b64Digit(str, i)
        var c1 = b64Digit(str, i + 1)
        if (c0 < 0 || c1 < 0) break
        var c2 = b64Digit(str, i + 2)
        var c3 = b64Digit(str, i + 3)
        out[o++] = (c0 << 2) | (c1 >> 4)
        if (c2 >= 0) {
            out[o++] = ((c1 & 15) << 4) | (c2 >> 2)
            if (c3 >= 0) {
                out[o++] = ((c2 & 3) << 6) | c3
            }
        }
        if (c2 < 0 || c3 < 0) break
    }
    return out.subarray(0, o)
}
