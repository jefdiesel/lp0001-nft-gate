// SPDX-License-Identifier: MIT OR Apache-2.0
// NFTs from a prompt (0.10.0): words and logic for the `lez.nft.mint` intent. Another app hands
// over a collection and what the person typed; Logos Pioneers shows one sheet and claims the
// copy. Pure Qt 6.9.2 / 6.11 V4 JavaScript (no ?., ??, BigInt, generators, async/await, class).

import { cleanText, formatNumber, shortAccount } from "./collections_ui.mjs"

export var INTENT = "lez.nft.mint"
// Basecamp gives a provider 10 minutes to answer: answer by 9.
export var ANSWER_BY_MS = 9 * 60 * 1000
export var CHECK_AGAIN_MS = 12000

export var CHECKING = "Checking that this one is free…"
export var STARTING = "Starting your claim…"
export var NO_CORE = "Logos Pioneers didn't answer. Nothing was sent. Try again in a minute."
export var CANCELLED = "You cancelled in Logos Pioneers. Nothing was sent or paid."
export var BUSY = "Logos Pioneers is already claiming an NFT. Try again when it is done."
export var UPDATE = "This request needs a newer Logos Pioneers."
export var WORKING = "Your claim is still being sent. It shows in Logos Pioneers → Collections once it is in a block."
export var FAUCET_SENT = "Test LEZ is on its way. Claim turns on once it arrives."

// The request as plain text values; an app hands over text only.
export function plain(params) {
    var p = params && typeof params === "object" ? params : {}
    function text(v) { return typeof v === "string" ? v : "" }
    return { version: text(p.version), config: text(p.config).trim(), prompt: text(p.prompt) }
}

export function answer(ok, state, message, p) {
    return { ok: ok, state: state, message: message, config: p.config, prompt: p.prompt, words: "", holding: "", number: 0, tx: "" }
}

function lez(v) { return formatNumber(String(v)) + " LEZ" }

// What the sheet shows for the core's quote: the collection's name and words are its maker's.
export function sheet(quote) {
    if (!quote || !quote.collection) return null
    var c = quote.collection
    return {
        name: cleanText(c.name, 64),
        title: "Claim this " + cleanText(c.name, 64) + " NFT?",
        description: cleanText(c.description, 300),
        rows: [
            { label: "Made from", value: quote.prompt },
            { label: "Claimed", value: formatNumber(c.minted) + " of " + formatNumber(c.copies) },
            { label: "Price", value: "Free. The network fee is about " + lez(quote.likely) + "." },
            { label: "Paid from", value: "Your Pioneers account " + shortAccount(quote.account) + ", which holds " + lez(quote.balance) }
        ],
        note: "What you typed is public and stays on the NFT.",
        short: quote.enough === true ? "" : "Your Pioneers account needs " + lez(quote.total) + " to send this. What isn't used stays in it."
    }
}
