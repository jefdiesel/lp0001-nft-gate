// SPDX-License-Identifier: MIT OR Apache-2.0
// Pure view-model, form validation, list verification/merge, and status copy for the
// Logos Pioneers Collections tab. Pure Qt 6.9.2 / 6.11 V4 JavaScript (no ?., ??, BigInt,
// async/await, class, TextEncoder, or reserved words after a dot).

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

export var NOT_ENTERED_LINE = "Claiming and adding collections are for Pioneers who entered the room."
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

// A Completion copy's note as the core read it (0.8.1: character, picture, score, time, lives
// lost, every number a string), or null when the copy has none or it failed a check.
function completionNote(copy) {
    var n = copy && copy.completion
    if (!n || typeof n !== "object") return null
    var character = cleanText(n.character, 40)
    var score = String(n.score === undefined || n.score === null ? "" : n.score)
    var lost = String(n.lives_lost === undefined || n.lives_lost === null ? "" : n.lives_lost)
    var time = String(n.time || "")
    if (character === "" || !/^[0-9]{1,10}$/.test(score) || !/^[0-9]{1,6}$/.test(lost)
        || !/^[0-9]{1,3}:[0-5][0-9][.][0-9][0-9]$/.test(time)) return null
    return { character: character, score: score, time: time, lost: lost, picture: String(n.picture || "") }
}

// The picture a held copy shows (0.8.1): a Completion copy's own picture from its note (a 384 ×
// 384 picture on ChunkTech), else as heldCopyUri says. A copy with no readable note shows its
// collection's picture.
export function heldCopyPicture(copy) {
    var c = copy || {}
    var note = completionNote(c)
    if (note && /^cid:\/\/[1-9A-HJ-NP-Za-km-z]{20,120}$/.test(note.picture)) return note.picture
    return heldCopyUri(c.uri, c.copy_number, c.records_copies)
}

// The game lines under a Completion copy's picture (0.8.1): "Elf · Score 9,970 · Time 8:32.25 ·
// 0 lives lost". "" when it has no readable note.
export function completionLine(copy) {
    var note = completionNote(copy)
    if (!note) return ""
    var lost = Number(note.lost)
    return note.character + " · Score " + formatNumber(note.score) + " · Time " + note.time
        + " · " + formatNumber(lost) + (lost === 1 ? " life lost" : " lives lost")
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

function finisherOf(raw) {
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
            heldCopyNumber: held ? Math.max(0, Math.floor(Number(held.copy_number || held.copyNumber || 0))) : 0,
            // Mint v2: copies have numbers on chain and may each have their own picture.
            recordsCopies: item.records_copies === true,
            copiesLine: minter !== "" ? printedLine(minted) : copiesCountLine(minted, copies),
            // Mint v3: only the minter claims (no Claim button); a Finisher collection names
            // its game.
            minter: minter,
            description: cleanText(item.description, MAX_DESCRIPTION_BYTES),
            finisher: finisherOf(item.finisher)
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

// The core's own words for a failed call, or `fallback` when it gave none.
export function replyError(res, fallback) {
    if (noAnswer(res) || !res.error) return fallback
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
