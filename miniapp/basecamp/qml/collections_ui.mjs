// SPDX-License-Identifier: MIT OR Apache-2.0
// Pure view-model, form validation, list verification/merge, and status copy for the
// Logos Pioneers Collections tab. Pure Qt 6.9.2 / 6.11 V4 JavaScript (no ?., ??, BigInt,
// async/await, class, TextEncoder, or reserved words after a dot).

export var MAX_COLLECTIONS = 200
export var MAX_NAME_BYTES = 64
export var MAX_COPIES = 11111
export var MAX_URI_BYTES = 256
export var MAX_STORED_BYTES = 262144
export var MAX_SOURCE_SIDE = 1024
export var THUMB_SIDE = 128

export var TAB_PIONEER = "pioneer"
export var TAB_COLLECTIONS = "collections"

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
    "add-pending",
    "add-done",
    "faucet-refused"
]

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

export function validateCidInput(raw) {
    var s = String(raw || "").trim()
    if (s === "") {
        return { ok: false, uri: "", error: "Paste a cid:// picture address." }
    }
    if (utf8ByteLength(s) > MAX_URI_BYTES) {
        return { ok: false, uri: "", error: "Picture address is too long (maximum 256 bytes)." }
    }
    if (hasControlChar(s) || /\s/.test(s)) {
        return { ok: false, uri: "", error: "Picture address cannot contain spaces or control characters." }
    }
    var bare = s.indexOf("cid://") === 0 ? s.slice(6) : s
    if (bare.indexOf("z") !== 0 || bare.length < 16 || !/^[1-9A-HJ-NP-Za-km-z]+$/.test(bare)) {
        return { ok: false, uri: "", error: "Enter a valid LEZ picture address starting with cid://z…." }
    }
    return { ok: true, uri: "cid://" + bare, error: "" }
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

export function validateAddForm(opts) {
    var o = opts || {}
    var nameCheck = validateCollectionName(o.name)
    var copiesCheck = validateCopies(o.copies)
    var mode = o.pictureMode === "cid" ? "cid" : "file"
    var pictureError = ""
    if (mode === "cid") {
        var cidCheck = validateCidInput(o.pastedCid)
        if (!cidCheck.ok) {
            pictureError = cidCheck.error
        } else if (o.cidChecking) {
            pictureError = "Checking the picture on chain…"
        } else if (o.cidError) {
            pictureError = String(o.cidError)
        } else if (!o.cidVerified) {
            pictureError = "Check the cid:// picture on chain before adding."
        }
    } else {
        if (String(o.picturePath || "").trim() === "") {
            pictureError = "Choose a PNG, JPEG, GIF, or WebP picture."
        } else if (o.pictureError) {
            pictureError = String(o.pictureError)
        } else if (!o.pictureReady) {
            pictureError = "Choose a valid picture (at most 256 KiB stored and 1024 px a side)."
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
        if (!isValidBase58Id(cfg) || !isValidBase58Id(creator) || name === "" || copies < 1 || copies > MAX_COPIES) {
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
            heldCopyNumber: held ? Math.max(1, Math.floor(Number(held.copy_number || held.copyNumber || 1))) : 0,
            copiesLine: copiesCountLine(minted, copies)
        })
    }
    return { items: out, dropped: dropped }
}

export function claimStatusLine(step, name, copyNumber, errText) {
    var st = String(step || "")
    var cleanName = cleanText(name, MAX_NAME_BYTES) || "this collection"
    if (st === "faucet") return "Asking the faucet…"
    if (st === "waiting") return "Waiting for the test LEZ…"
    if (st === "claiming") return "Claiming…"
    if (st === "done") return "You hold copy #" + Math.max(1, Math.floor(Number(copyNumber) || 1)) + " of " + cleanName + "."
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

export function base64ToBytes(b64) {
    var str = String(b64 || "").replace(/[^A-Za-z0-9+/=]/g, "")
    var table = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    var out = []
    for (var i = 0; i < str.length; i += 4) {
        var c0 = table.indexOf(str.charAt(i))
        var c1 = table.indexOf(str.charAt(i + 1))
        var ch2 = str.charAt(i + 2)
        var ch3 = str.charAt(i + 3)
        var c2 = ch2 === "=" || ch2 === "" ? -1 : table.indexOf(ch2)
        var c3 = ch3 === "=" || ch3 === "" ? -1 : table.indexOf(ch3)
        if (c0 < 0 || c1 < 0) break
        out.push((c0 << 2) | (c1 >> 4))
        if (c2 >= 0) {
            out.push(((c1 & 15) << 4) | (c2 >> 2))
            if (c3 >= 0) {
                out.push(((c2 & 3) << 6) | c3)
            }
        }
    }
    return out
}
