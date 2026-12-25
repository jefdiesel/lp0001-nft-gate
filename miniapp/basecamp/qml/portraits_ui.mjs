// SPDX-License-Identifier: MIT OR Apache-2.0
// Portraits tab (0.8.0): seed and count checks, the reply of logos_pioneers_core's
// portraits_generate / portraits_replace / portraits_save as a view model, list edits, pixel
// runs for a nearest-neighbour Canvas, and the tab's words. The portraits themselves are drawn
// by the core (portraits.rs); nothing here draws or decides a trait.
// Pure Qt 6.9.2 / 6.11 V4 JavaScript (no ?., ??, BigInt, generators, async/await, class,
// TextEncoder, Array sorting, or reserved words after a dot).

import { base64ToBytes, cleanText, formatNumber, noAnswer } from "./collections_ui.mjs"

export var GRID = 24
export var MAX_COUNT = 100
export var MAX_SEED_CHARS = 32
export var DEFAULT_COUNT = "12"
// Grid tiles draw each portrait pixel as a 3×3 block; the large view as 12×12 (10×10 when narrow).
export var TILE_SIDE = 72
export var BIG_SIDE = 288
export var BIG_SIDE_NARROW = 240
// Seed letters: no 0/O or 1/I/L, so a seed read aloud or copied by hand stays the same.
export var SEED_ALPHABET = "ABCDEFGHJKMNPQRSTUVWXYZ23456789"

// The seed of the stub screens (stub_portraits.mjs holds its portraits, made by the core).
export var STUB_SEED = "LANTERN-24"

export var PORTRAIT_STUB_MODES = [
    "portraits-empty",
    "portraits-grid",
    "portraits-big",
    "portraits-handoff"
]

export var INTRO_LINE = "Make a set of 24 × 24 pixel portraits from a seed, then turn them into a collection with one picture per copy. Logos Pioneers draws them itself: the same seed always gives the same portraits, and no two in a set look the same."
export var COUNT_HINT = "1 to 100. The faucet can pay for storing up to 100 pictures."
export var EMPTY_LINE = "No portraits yet. Press Generate to draw them."
export var HANDOFF_LINE = "Each portrait becomes one copy's own picture: copy 1 gets #1, copy 2 gets #2, and so on. The faucet can pay for storing them. You check the form, which says who pays, and approve on the Collections tab, as with any collection."
export var NOT_ENTERED_LINE = "Making a collection is for Pioneers who entered the room. Enter the room first; your portraits stay here."
export var PENDING_LINE = "Finish or discard the collection you started first (Collections tab, Add a collection)."
export var BUSY_ADD_LINE = "A collection is being added right now. Wait for it to finish, then try again."
export var NO_PER_COPY_LINE = "One picture per copy isn't offered right now, so these portraits can't become a collection yet. Try again later."
export var NOTE_STAYS_LINE = "This list stays in the app: a collection doesn't store a description."

export function isPortraitsStubMode(mode) {
    var m = String(mode || "")
    for (var i = 0; i < PORTRAIT_STUB_MODES.length; i++) {
        if (PORTRAIT_STUB_MODES[i] === m) return true
    }
    return false
}

// A new seed, e.g. "K7QH-2MXA". `rand` returns a number in [0, 1) (Math.random in the app).
export function randomSeed(rand) {
    var r = typeof rand === "function" ? rand : Math.random
    var out = ""
    for (var i = 0; i < 8; i++) {
        if (i === 4) out += "-"
        var k = Math.floor(Number(r()) * SEED_ALPHABET.length)
        if (!(k >= 0)) k = 0
        if (k >= SEED_ALPHABET.length) k = SEED_ALPHABET.length - 1
        out += SEED_ALPHABET.charAt(k)
    }
    return out
}

// The core's seed rule: 1 to 32 characters after trimming, letters A–Z or a–z, digits, spaces,
// "-", "_" or "." only.
export function validateSeed(raw) {
    var clean = String(raw === undefined || raw === null ? "" : raw).replace(/^\s+|\s+$/g, "")
    if (clean === "") return { ok: false, clean: "", error: "Enter a seed, or press Shuffle for a new one." }
    if (clean.length > MAX_SEED_CHARS) return { ok: false, clean: clean, error: "A seed is at most " + MAX_SEED_CHARS + " characters." }
    if (!/^[A-Za-z0-9 ._-]+$/.test(clean)) {
        return { ok: false, clean: clean, error: "A seed can use letters, digits, spaces, dashes, dots and underscores only." }
    }
    return { ok: true, clean: clean, error: "" }
}

// A whole number from 1 to 100, given as text.
export function validateCount(raw) {
    var t = String(raw === undefined || raw === null ? "" : raw).replace(/^\s+|\s+$/g, "")
    var bad = { ok: false, count: 0, error: "Portraits: a whole number from 1 to " + MAX_COUNT + "." }
    if (!/^[0-9]{1,6}$/.test(t)) return bad
    var n = parseInt(t, 10)
    if (!(n >= 1 && n <= MAX_COUNT)) return bad
    return { ok: true, count: n, error: "" }
}

// "48213" → "48,213" for digit strings of any length (the core sends big numbers as text).
export function groupDigits(text) {
    var s = String(text || "").replace(/^0+(?=[0-9])/, "")
    if (!/^[0-9]+$/.test(s)) return ""
    var out = ""
    for (var i = 0; i < s.length; i++) {
        if (i > 0 && (s.length - i) % 3 === 0) out += ","
        out += s.charAt(i)
    }
    return out
}

// One portrait of a core reply as the view uses it; null when it isn't a good one.
export function portraitFromReply(p) {
    if (!p || typeof p !== "object") return null
    var draw = Number(p.draw)
    if (!(draw >= 0) || Math.floor(draw) !== draw) return null
    var side = Number(p.side || 0)
    if (side !== GRID) return null
    var bytes = base64ToBytes(String(p.rgba_b64 || ""))
    if (bytes.length !== GRID * GRID * 4) return null
    var traits = []
    var src = Array.isArray(p.traits) ? p.traits : []
    for (var i = 0; i < src.length; i++) {
        var t = src[i] || {}
        traits.push({
            trait: cleanText(String(t.trait || ""), 40),
            value: cleanText(String(t.value || ""), 40),
            percent: cleanText(String(t.percent || ""), 12)
        })
    }
    return {
        draw: draw,
        key: String(p.key || ""),
        traits: traits,
        oneIn: groupDigits(p.one_in),
        pngBytes: Math.max(0, Math.floor(Number(p.png_bytes) || 0)),
        pixels: { width: GRID, height: GRID, bytes: bytes }
    }
}

// The reply of portraits_generate: {ok, list, seed, lastDraw, error}.
export function portraitsFromReply(res) {
    if (noAnswer(res)) return { ok: false, list: [], seed: "", lastDraw: -1, error: "Basecamp didn't answer in time. Press Generate again." }
    if (res.ok !== true) return { ok: false, list: [], seed: "", lastDraw: -1, error: cleanText(String(res.error || "Could not draw the portraits."), 220) }
    var src = Array.isArray(res.portraits) ? res.portraits : []
    var list = []
    for (var i = 0; i < src.length; i++) {
        var item = portraitFromReply(src[i])
        if (item === null) return { ok: false, list: [], seed: "", lastDraw: -1, error: "The portraits came back damaged. Press Generate again." }
        list.push(item)
    }
    if (list.length === 0) return { ok: false, list: [], seed: "", lastDraw: -1, error: "No portraits came back. Press Generate again." }
    return { ok: true, list: list, seed: String(res.seed || ""), lastDraw: Number(res.last_draw), error: "" }
}

// A copy of `list` without item `i`.
export function removeAt(list, i) {
    var out = []
    for (var k = 0; k < list.length; k++) if (k !== i) out.push(list[k])
    return out
}

// A copy of `list` with item `i` replaced.
export function replaceAt(list, i, item) {
    var out = []
    for (var k = 0; k < list.length; k++) out.push(k === i ? item : list[k])
    return out
}

export function drawsOf(list) {
    var out = []
    for (var k = 0; k < list.length; k++) out.push(list[k].draw)
    return out
}

// Where the large view goes after item `i` was removed from a list now `left` long.
export function bigAfterRemove(big, i, left) {
    if (big < 0 || left <= 0) return -1
    if (big > i) return big - 1
    if (big === i) return Math.min(i, left - 1)
    return big
}

// Whole canvas pixels per portrait pixel (nearest-neighbour: never a fraction).
export function pixelScale(side) {
    return Math.max(1, Math.floor(Number(side || 0) / GRID))
}

export function bigSide(width) {
    return Number(width || 0) >= BIG_SIDE + 6 ? BIG_SIDE : BIG_SIDE_NARROW
}

// Runs of one colour along each row of RGBA pixels: [{x, y, n, color}], for fillRect painting.
export function pixelRuns(pixels) {
    var out = []
    if (!pixels || !pixels.bytes) return out
    var w = Number(pixels.width)
    var h = Number(pixels.height)
    var b = pixels.bytes
    if (!(w > 0 && h > 0) || b.length !== w * h * 4) return out
    for (var y = 0; y < h; y++) {
        var x = 0
        while (x < w) {
            var at = (y * w + x) * 4
            var n = 1
            while (x + n < w) {
                var nx = (y * w + x + n) * 4
                if (b[nx] !== b[at] || b[nx + 1] !== b[at + 1] || b[nx + 2] !== b[at + 2] || b[nx + 3] !== b[at + 3]) break
                n++
            }
            if (b[at + 3] > 0) {
                out.push({ x: x, y: y, n: n, color: "rgba(" + b[at] + "," + b[at + 1] + "," + b[at + 2] + "," + (b[at + 3] / 255) + ")" })
            }
            x += n
        }
    }
    return out
}

export function generatingLine(count) {
    return "Generating " + formatNumber(count) + (count === 1 ? " portrait…" : " portraits…")
}

export function generatedLine(count, seed) {
    return formatNumber(count) + (count === 1 ? " portrait" : " portraits") + " from seed " + seed + ". Tap one to see it large."
}

export function removedLine(number, left) {
    return "Removed #" + number + ". " + formatNumber(left) + (left === 1 ? " portrait" : " portraits") + " left."
}

export function replacedLine(number) {
    return "Replaced #" + number + " with a new portrait."
}

export function oneInLine(oneIn) {
    var t = String(oneIn || "")
    return t === "" ? "" : "About 1 in " + t + " portraits has this exact mix."
}

export function pictureLine(item, number, total) {
    if (!item) return ""
    return "#" + number + " of " + formatNumber(total) + " · a " + formatNumber(item.pngBytes) + "-byte picture, 240 × 240"
}

export function setSizeLine(list) {
    var total = 0
    for (var i = 0; i < list.length; i++) total += Number(list[i].pngBytes || 0)
    if (list.length === 0) return ""
    return formatNumber(list.length) + (list.length === 1 ? " picture, " : " pictures, ") + formatNumber(total) + " bytes in all"
}

export function handoffDoneLine(count) {
    return "Opened Add a collection with " + formatNumber(count) + (count === 1 ? " picture" : " pictures") + " on the Collections tab. Check the form there, then press Add collection."
}

// The add form still holds the pictures handed over from Portraits (folder = where they were saved).
export function handoffNoteApplies(addPictures, folder) {
    var f = String(folder || "")
    if (f === "" || !Array.isArray(addPictures) || addPictures.length === 0) return false
    var prefix = f.charAt(f.length - 1) === "/" ? f : f + "/"
    for (var i = 0; i < addPictures.length; i++) {
        var p = String((addPictures[i] && addPictures[i].path) || "")
        if (p.indexOf(prefix) !== 0) return false
    }
    return true
}

// The plain refusal for a hand-off, or "" when it can go ahead.
export function handoffBlocked(opts) {
    var o = opts || {}
    if (!o.count) return "Generate portraits first."
    if (o.entered !== true) return NOT_ENTERED_LINE
    if (o.adding === true) return BUSY_ADD_LINE
    if (o.pending === true) return PENDING_LINE
    if (o.listKnown === true && o.perCopy !== true) return NO_PER_COPY_LINE
    return ""
}
