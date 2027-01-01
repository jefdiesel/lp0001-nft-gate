// SPDX-License-Identifier: MIT OR Apache-2.0
// Sharing a claimed piece (0.12.1): what is said on X and in Somewhere, and the picture as
// Somewhere takes it. Pure Qt 6.9.2 / 6.11 V4 JavaScript (no ?., ??, BigInt, generators, class).

import { cleanText, formatNumber, stripPrefix } from "./collections_ui.mjs"

export var SOMEWHERE = "somewhere.compose"
// The one limit for a picture handed to Somewhere, in bytes of the PNG.
export var PICTURE_MAX_BYTES = 307200
// Basecamp refuses a string of more than 65,536 characters between apps, so the picture's base64
// goes as a list of parts, in order.
export var PART_CHARS = 60000

export var SAVING = "Saving…"
export var OPENING = "Opening…"
export var OPENED_X = "X opened in your browser. Nothing is posted until you post it there."
export var OPENED_SOMEWHERE = "Somewhere is open. If you had already started a post there, finish it and share again."
// The core is still reading whose piece it is: asked again this often, this many times.
export var READ_AGAIN_MS = 1500
export var READ_TRIES = 8
// A claim's block was replaced between what the page shows and the press.
export var CHANGED = "The testnet replaced the block with your claim. Looking at which one is yours now…"
export var MOVED = "Your claim was drawn again, so this one is yours now. Nothing was opened or saved."
export var CHECKING = "Checking that it is still yours…"
export var UPDATE_SOMEWHERE = "Update Somewhere to share there."
export var NOT_READ = "The chain is slow to answer, so it isn't sure that this one is still yours. Try again in a minute."
export var TOO_BIG = "This picture is too big for Somewhere. Download it and add it there yourself."
export var NO_ANSWER = "Logos Pioneers didn't answer. Try again in a minute."

// The collections with a page of their own, by config.
var HOMES = { "9qoqdqgy1PZvEzo5kCmN5yAJb3nLoKoAQdnoYTHTGWkp": "https://nameswallet.app/skulls/" }

export function homeOf(config) {
    var c = stripPrefix(config)
    return Object.prototype.hasOwnProperty.call(HOMES, c) ? HOMES[c] : ""
}

// "I got Skulls #940 of 1,111, on Logos. <page>", or with a name of its own "I got Bone King,
// 940 of 1,111, on Logos.": `n` is its place in the collection, from 1.
export function shareText(name, n, copies, config) {
    var what = cleanText(name, 120)
    var at = Math.floor(Number(n) || 0), of = Math.floor(Number(copies) || 0)
    if (at > 0 && of > 1) {
        var ends = new RegExp("#" + at + "$").test(what)
        what += ends ? " of " + formatNumber(of) : ", " + formatNumber(at) + " of " + formatNumber(of)
    }
    var home = homeOf(config)
    return "I got " + what + ", on Logos." + (home !== "" ? " " + home : "")
}

// A held copy as it is shared: {config, row, name, n, copies, picture}, or null while it is being
// drawn. `picture`: the core can make its file. Pictures drawn from a prompt or a game's run are not
// in their collection's file.
export function shareOf(copy, title, copies) {
    var c = copy && typeof copy === "object" ? copy : null
    if (c === null) return null
    if (c.random === true) {
        if (c.row === null || c.row === undefined) return null
        return { config: stripPrefix(c.config), row: String(c.row), name: title, n: Number(c.row) + 1, copies: copies, picture: true, holding: stripPrefix(c.holding) }
    }
    var n = Math.floor(Number(c.copy_number) || 0)
    var own = !!c.prompt || !!c.completion
    return { config: stripPrefix(c.config), row: n > 0 ? String(n - 1) : "", name: cleanText(c.name, 120) + (n > 0 ? " #" + n : ""), n: n, copies: copies, picture: n > 0 && !own }
}

// The PNG's base64 in parts for Somewhere, or null when it is too big or isn't there.
export function pictureParts(png) {
    var s = typeof png === "string" ? png : ""
    if (s === "" || Math.floor(s.length * 3 / 4) - (/==$/.test(s) ? 2 : /=$/.test(s) ? 1 : 0) > PICTURE_MAX_BYTES) return null
    var out = []
    for (var i = 0; i < s.length; i += PART_CHARS) out.push(s.slice(i, i + PART_CHARS))
    return out
}

// Basecamp's answer for the person: {words, tone}. ok means that Somewhere took it, not that
// anything was posted.
export function somewhereWords(reply) {
    var r = reply
    if (typeof r === "string") { try { r = JSON.parse(r) } catch (e) { r = null } }
    if (r && (r.ok === true || r.success === true)) return { words: OPENED_SOMEWHERE, tone: "good" }
    var error = String((r && r.error) || "")
    if (error === "cancelled") return { words: "Cancelled. Nothing was shared.", tone: "" }
    if (error === "timeout") return { words: "Somewhere didn't answer. Open it and look before you try again.", tone: "bad" }
    if (error === "bad_request" || error === "failed") return { words: "Somewhere couldn't take it. Nothing was shared.", tone: "bad" }
    return { words: UPDATE_SOMEWHERE, tone: "bad" }
}

// The core's refusal in its own words.
export function coreWords(res) {
    return cleanText(String((res && res.error) || ""), 300) || NO_ANSWER
}
