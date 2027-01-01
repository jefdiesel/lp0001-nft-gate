// SPDX-License-Identifier: MIT OR Apache-2.0
// Sending an NFT to another wallet (0.11.0): the words and small logic of SendCard.qml. The core
// (method `nft_send`, job `nft_send`) checks and sends. Pure Qt 6.9.2 / 6.11 V4 JavaScript (no
// ?., ??, BigInt, generators, async/await, class).

import { copyTitle, formatNumber, shortAccount, stripPrefix } from "./collections_ui.mjs"

export var INTRO = "Send it to another wallet, such as Names Wallet or Wallez. The other person gets an account ready for this collection first: they open this link in their wallet, then send you the account."
export var IN_NAMES = "In Names Wallet: Collectibles → Receive an NFT, paste the link, press Get an account ready, and copy the account."
export var HINT = "Public/…"
export var CHECKING = "Checking the account on chain…"
export var STARTING = "Sending your NFT. This takes a minute or two, sometimes longer…"
export var FOR_GOOD = "This can't be undone. Only the owner of that account could send it back."
export var EARLIER = "An earlier send of this NFT was never seen in a block. If that one still lands, this one won't: only one of the two can."
export var UPDATE = "Sending needs Logos Pioneers Wallet 0.9.1 or newer. Update \"Logos Pioneers Wallet\" in Basecamp's Package Manager, then close Basecamp and open it again."
export var NO_ANSWER = "Logos Pioneers didn't answer. Nothing was sent. Try again in a minute."
export var NOT_CONFIRMED = "Logos Pioneers didn't answer in time. Checking whether it was sent…"
export var PASTE_FIRST = "Paste the account the other person sent you."

// Whether the wallet module can send: 0.9.0 and later list the NFTs that were sent.
export function coreCanSend(state) { return !!state && Array.isArray(state.sent_copies) }

// What the receiver opens in their wallet; "" when the copy's collection isn't known.
export function link(program, copy) {
    var def = copy ? stripPrefix(copy.definition) : ""
    return program && def ? "nft:" + program + "/" + def : ""
}

// The core takes text.
export function args(holding, to) { return JSON.stringify({ holding: String(holding), to: String(to || "").trim() }) }

function lez(v) { return formatNumber(String(v)) + " LEZ" }

// What stays behind: the number, picture, words and run are recorded for the account the copy was
// made into, not on the NFT itself.
export function staysLine(copy, ownPicture) {
    var c = copy || {}
    var parts = []
    if (c.random !== true && Number(c.copy_number || 0) > 0) parts.push("number")
    if (ownPicture || c.random === true) parts.push("own picture")
    if (c.prompt) parts.push("words")
    if (c.completion) parts.push("game details")
    if (parts.length === 0) return ""
    var last = parts.pop()
    var list = parts.length > 0 ? parts.join(", ") + " and " + last : last
    return "Its " + list + " may not show in the other wallet. The NFT itself holds only its collection."
}

export function confirmRows(quote) {
    var q = quote || {}
    return [
        { label: "NFT", value: copyTitle(q), code: false },
        { label: "To", value: "Public/" + stripPrefix(q.to), code: true },
        { label: "Network fee", value: "About " + lez(q.likely) + ", " + lez(q.total) + " at most, from your Logos Pioneers account", code: false }
    ]
}

export function shortLine(quote) {
    if (!quote || quote.enough === true) return ""
    return "Your Logos Pioneers account needs " + lez(quote.total) + " for the fee and holds " + lez(quote.balance) + ". Get test LEZ under Your Pioneer, then check again."
}

// How a refused check reads: the core's words, and whether the receiver has something to do.
export function refusal(res) {
    if (!res || typeof res !== "object" || (!res.code && !res.message)) return { words: NO_ANSWER, next: "" }
    var next = ""
    if (res.code === "not_ready") next = "Send them the link above. They get an account ready with it and send you that account."
    if (res.code === "full" || res.code === "other_collection") next = "Send them the link above again to get a new one ready."
    return { words: String(res.message || NO_ANSWER), next: next }
}

// The NFTs that left this wallet, newest first.
export function sentLines(list) {
    var out = []
    for (var i = 0; Array.isArray(list) && i < list.length; i++) {
        var s = list[i]
        if (!s || !s.to) continue
        out.push({ holding: String(s.holding || ""), to: "Public/" + stripPrefix(s.to),
            line: copyTitle(s) + " went to " + shortAccount(s.to) + (Number(s.block) > 0 ? " in block " + formatNumber(s.block) : "") + "." })
    }
    return out
}

export function anySending(copies) {
    return Array.isArray(copies) && copies.some(function(c) { return !!c && !!c.sending })
}
