// SPDX-License-Identifier: MIT OR Apache-2.0
// NFTs from a prompt (0.10.0): words and logic for the `lez.nft.mint` intent. Another app hands
// over a collection and what the person typed; Logos Pioneers shows one sheet and claims the
// copy. Pure Qt 6.9.2 / 6.11 V4 JavaScript (no ?., ??, BigInt, generators, async/await, class).

import { appTitle, cleanText, drawnPicture, formatNumber, mintedRow, pieceRows, pieceUri, shortAccount } from "./collections_ui.mjs"

export var INTENT = "lez.nft.mint"
// Basecamp gives a provider 10 minutes to answer: answer by 9.
export var ANSWER_BY_MS = 9 * 60 * 1000
export var CHECK_AGAIN_MS = 12000

export var CHECKING = "Checking that this one is free…"
// A random collection (0.12.0): the request has no prompt, and which one it is comes out after.
export var CHECKING_RANDOM = "Checking the collection…"
export var RANDOM_NOTE = "Which one you get is random. It shows about half a minute after your claim is in."
export var NOT_DRAWN_YET = "It shows in Logos Pioneers → Collections once it is drawn."
export var READING_PIECE = "Getting its picture…"
export var STARTING = "Starting your claim…"
export var NO_CORE = "Logos Pioneers didn't answer. Nothing was sent. Try again in a minute."
export var CANCELLED = "You cancelled in Logos Pioneers. Nothing was sent or paid."
export var BUSY = "Logos Pioneers is already claiming an NFT. Try again when it is done."
export var WAITING = "Logos Pioneers has another NFT open. Claim or cancel that one first."
export var REPLACED = "You chose another one. Nothing was sent or paid for this one."
export var UPDATE = "This request needs a newer Logos Pioneers."
export var WORKING = "Your claim is still being sent. It shows in Logos Pioneers → Collections once it is in a block."
// An earlier claim of the same words was cut off (core 0.8.3): Claim is a second yes then.
export var MAYBE_SENT = "An earlier claim of this NFT may still be on its way. Claim again only if it doesn't show up."
export var AGAIN = "Claim again"
export var PUBLIC_NOTE = "What you typed is public and stays on the NFT."
// What the sheet asks Names Wallet for: about 40 claims' fees.
export var FROM_NAMES = "50000000"
export var FROM_NAMES_LABEL = "Add 50,000,000 LEZ from Names Wallet"
export var NAMES_SENT = "Names Wallet sent it. Claim turns on once it arrives."
// LEZ sent from either place shows here after a block or two. The buttons that ask for it rest
// that long, so a second press can't send it twice; then they come back.
export var ARRIVES_WITHIN_MS = 5 * 60 * 1000
export var ON_ITS_WAY = "LEZ is on its way. Claim turns on once it arrives."
export var NOT_ARRIVED = "The LEZ hasn't arrived yet. You can wait, or ask again."
export var FAUCET_SENT = "Test LEZ is on its way. Claim turns on once it arrives."

// The faucet's refusal in its own words. No connection: the core adds the address and the network's
// own error, which nobody needs. No answer in time: it may have paid, so nobody is told it didn't.
export function faucetWords(res) {
    var said = cleanText(String((res && (res.error || res.message)) || ""), 300)
    if (said === "" || /timed? ?out/i.test(said + String((res && res.error_detail) || ""))) return "The faucet didn't answer. If it paid, the LEZ shows here in a few minutes. If not, ask again then."
    if (res.unreachable === true) return "Could not reach the faucet. Check your connection and try again."
    return said
}

// Names Wallet's refusal. Without a wallet it answers with words meant for the asking app.
export function namesWords(words) {
    var said = cleanText(String(words || ""), 300)
    if (said === "") return "Names Wallet didn't answer. Nothing was sent."
    if (/has no wallet/i.test(said)) return "Names Wallet has no wallet yet. Open Names Wallet and create one, then press this again."
    return said
}

// The request as plain text values; an app hands over text only.
export function plain(params) {
    var p = params && typeof params === "object" ? params : {}
    function text(v) { return typeof v === "string" ? v : "" }
    return { version: text(p.version), config: text(p.config).trim(), prompt: text(p.prompt) }
}

export function answer(ok, state, message, p) {
    if (p.prompt === "") return { ok: ok, state: state, message: message, config: p.config, holding: "", number: 0, row: null, piece: null, tx: "" }
    return { ok: ok, state: state, message: message, config: p.config, prompt: p.prompt, words: "", holding: "", number: 0, tx: "" }
}

// What the core is told: the request, and the person's second yes if they gave one.
export function coreArgs(params, again) {
    var p = { version: params.version, config: params.config }
    if (params.prompt !== "") p.prompt = params.prompt
    if (again) p.again = true
    return JSON.stringify(p)
}

// The newest claim that collections_state lists as sent, or maybe sent, and not seen yet.
export function newestSent(list) {
    var out = null
    for (var i = 0; Array.isArray(list) && i < list.length; i++) {
        var c = list[i], ms = c ? Number(c.sent_ms) : 0
        if (ms > 0 && typeof c.prompt === "string" && (!out || ms > out.sentMs)) {
            out = { prompt: c.prompt, sentMs: ms, maybe: c.maybe === true }
            if (c.random === true) out.random = true
        }
    }
    return out
}

function lez(v) { return formatNumber(String(v)) + " LEZ" }

// The asking app as people know it: Basecamp hands over its module name only.
export function appLabel(requester) { return cleanText(appTitle(requester), 64) }

// "draw://<module>/<prompt>" for a collection whose copies are drawn from their prompt, else "".
export function pictureUri(p) { return drawnPicture(p) }

// The picture of a random collection: its cover, and once the claim `said` landed and is drawn,
// the piece it got.
export function randomPicture(quote, said) {
    var c = quote && quote.random === true ? quote.collection : null
    var uri = c ? String(c.uri || "") : ""
    if (uri.indexOf("cid://") !== 0) return ""
    return said && said.state === "landed" ? pieceUri(uri, said.row) : uri
}

// What the claim `said` got: [{label, value}], from its picture once that is read.
export function gotRows(said, pixels, of) {
    return said && said.state === "landed" && typeof said.row === "number" && pixels ? mintedRow(said.number, of).concat(pieceRows(pixels.piece)) : []
}

// `model` is sheet()'s, null until the core has answered.
export function title(model, phase, app) {
    if (phase === "ended") return model ? model.name : (app !== "" ? app : "Claim an NFT")
    if (model) return model.title
    return app !== "" ? "Claim this NFT for " + app + "?" : "Claim this NFT?"
}

// What the sheet shows for the core's quote: the collection's name and words are its maker's.
export function sheet(quote) {
    if (!quote || !quote.collection) return null
    var c = quote.collection
    var name = cleanText(c.name, 64)
    return {
        name: name,
        title: "Claim this " + name + " NFT?",
        rows: [
            { label: "Price", value: "Free. Only the network fee is paid, about " + lez(quote.likely) + "." },
            { label: "Paid from", value: "Your Logos Pioneers account " + shortAccount(quote.account) + ", which holds " + lez(quote.balance) },
            { label: "Claimed so far", value: formatNumber(c.minted) + " of " + formatNumber(c.copies) }
        ],
        short: quote.enough === true ? "" : "Logos Pioneers pays from its own account, separate from Names Wallet. It needs " + lez(quote.total) + " there before you can claim: more than the fee, because the exact fee is only known afterwards. What isn't used stays yours."
    }
}
