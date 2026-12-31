// SPDX-License-Identifier: MIT OR Apache-2.0
// Finisher NFTs (0.7.2): words and pure logic for the `lez.game.finish` intent and the
// Finisher collections on the Collections tab. LNS Browser hands over a finished run; Logos
// Pioneers shows one approval sheet, stores the run, opens a holding and asks the referee, who
// prints the copy. Pure Qt 6.9.2 / 6.11 V4 JavaScript (no ?., ??, BigInt, generators,
// async/await, class, TextEncoder, or reserved words after a dot).

import { appTitle, cleanText, formatNumber, shortAccount, stripPrefix } from "./collections_ui.mjs"

export var INTENT = "lez.game.finish"
export var INTENT_VERSION = "1"
// Basecamp passes strings of at most 64 KiB, so a run record of more characters can't arrive.
export var MAX_REPLAY_CHARS = 65536
// Answer LNS Browser by then: Basecamp gives a provider 10 minutes before it answers "timeout".
export var ANSWER_BY_MS = 9 * 60 * 1000
// While a printed copy is on its way, Pioneers asks the referee this often.
export var POLL_MS = 5000
// And stops asking after this long (the copy still shows on the next Refresh).
export var POLL_FOR_MS = 15 * 60 * 1000
export var QUOTE_TIMEOUT_MS = 45000
// A sheet short of LEZ reads the main account's balance again this often while it shows (0.7.2).
export var SHORT_CHECK_MS = 12000

export var FINISHER_STUB_MODES = [
    "finisher-list",
    "finisher-sheet",
    "finisher-sheet-short",
    "finisher-claiming",
    "finisher-accepted",
    "finisher-landed",
    "finisher-refused",
    "finisher-too-long",
    "finisher-retry",
    "finisher-duplicate",
    "finisher-stopped",
    "finisher-root-refused",
    "finisher-ended",
    "finisher-already",
    "finisher-unreachable",
    // Completion NFTs (0.8.1).
    "completion-copy",
    "completion-sheet",
    "completion-continue"
]

export function isFinisherStubMode(mode) {
    return FINISHER_STUB_MODES.indexOf(String(mode || "")) >= 0
}

export var CANCELLED_LINE = "You cancelled in Logos Pioneers. Nothing was sent or paid."
export var BUSY_LINE = "Logos Pioneers is already busy with a Finisher claim. Let it finish, then try again."
export var NO_CORE_LINE = "Logos Pioneers could not check this run just now. Try again from the finish screen."
export var TIMED_OUT_LINE = "Logos Pioneers is still working on your claim. See Logos Pioneers → Collections for how it ends."
// A second request for the claim that runs now: nothing new starts (0.7.2).
export var ALREADY_WORKING_LINE = "Logos Pioneers is already working on this claim. See Logos Pioneers → Collections."
// A second request while the sheet for the same game waits for Claim or Cancel.
// The core's words for a sheet left when the claim was paid for in part already.
export var LEFT_PAID_LINE = "Your claim is waiting in Logos Pioneers: part of it is already paid for. Go on from Logos Pioneers → Collections: nothing is paid twice."
export var ALREADY_SHOWING_LINE = "Logos Pioneers is already showing this claim. Press Claim or Cancel there."
// What the core says when it stopped opening a holding that the network never answered.
export var HOLDING_STOPPED_LINE = "The network didn't answer while opening your NFT holding. Nothing was paid for it. Try again."
// A run record naming its copy of the game as cid://… (the referee takes the listed root only).
export var ROOT_FORM_LINE = "This run record names its copy of the game in a form the referee doesn't take, so it can't be claimed. Nothing was paid. Update LNS Browser, finish the game again and claim from the finish screen."
export var STILL_ON_WAY_LINE = "Your Finisher NFT is on its way. It shows here once it is in a block."
// The core's words when sending a lost claim again gave up (0.7.2).
export var REFEREE_UNREACHABLE_LINE = "The referee couldn't be reached to take your claim back. Press Try again in a few minutes: your run record and NFT holding are already paid for, so nothing is paid again."
export var SHEET_NOTE_LINE = "The referee replays your run with its own copy of the game. If it finished the game, the referee prints your Finisher NFT at no cost."
// Completion NFTs (0.8.1): a game may also have one, printed only for a run with no Continue.
export var COMPLETION_NOTE_LINE = "The referee replays your run with its own copy of the game. If it finished the game without Continue, the referee prints your Completion NFT at no cost, with your character, score and time on it."
// The same for a game whose Completion copies carry a "no" field (0.8.2): their picture is drawn
// at random, whatever character was played.
export var COMPLETION_NOTE_RANDOM_LINE = "The referee replays your run with its own copy of the game. If it finished the game without Continue, the referee prints your Completion NFT at no cost, with your score and time on it."
// Why the sheet offers the NFT it does (the quote's `reason`).
export var REASON_CONTINUE_LINE = "This run used Continue, so it earns the Finisher NFT. For the Completion NFT, finish without Continue: when your lives run out, start again from level 1."
export var REASON_UPGRADE_LINE = "You hold this game's Finisher NFT. This run used no Continue, so it earns the Completion NFT too."
export var REASON_EARLIER_FINISHER_LINE = "Your Finisher NFT claim for this game is already under way, so this claim goes on with it. Once it is in, finish again without Continue for the Completion NFT."
export var REASON_STORED_EARLIER_LINE = "An earlier run of this game is already stored, so this claim goes on with it for the Finisher NFT. Once that is in, finish again without Continue for the Completion NFT."
export var REASON_EARLIER_CLEAN_LINE = "An earlier run of this game with no Continue is already stored, so this claim goes on with it for the Completion NFT."
// The core's words (finisher.rs) when the referee still found Continue in a run sent for the
// Completion NFT: nothing more is paid, and the holding stays.
export var USED_CONTINUE_LINE = "The referee found that this run used Continue, so it can't earn the Completion NFT. Nothing more was paid, and your stored run record is kept. Finish the game again without Continue, starting again from level 1 when your lives run out, and claim from its finish screen: your NFT holding is kept, so it isn't paid for again."

// "Finisher" or "Completion" (0.8.1).
export function nftWord(completion) {
    return completion === true ? "Completion" : "Finisher"
}

// The sheet's line on what the referee checks. `randomPicture`: the Completion copies carry a
// "no" field, so the character played isn't on them (0.8.2).
export function sheetNoteLine(completion, randomPicture) {
    if (completion !== true) return SHEET_NOTE_LINE
    return randomPicture === true ? COMPLETION_NOTE_RANDOM_LINE : COMPLETION_NOTE_LINE
}

// Whether the quote offers a Completion NFT of a collection whose copies carry a "no" field:
// its NFT definition is in `definitions` (the network's randomPictureCompletions, 0.8.2). The
// referee's games list doesn't say so, and a sheet comes before any copy of it is printed.
export function randomPictureQuote(quote, definitions) {
    var q = quote || {}
    if (q.nft !== "completion") return false
    var d = String(q.collection && typeof q.collection === "object" ? (q.collection.definition || "") : "").trim()
    var list = Array.isArray(definitions) ? definitions : []
    return d !== "" && list.indexOf(d) >= 0
}

// 0.9.0: the game's Finisher NFT moved to a new collection (you hold one of the earlier one), and
// a claim whose NFT holding was opened for the earlier collection (as the core's words).
export var REASON_MOVED_LINE = "This game's NFT moved to a new collection. Your copy of the earlier one stays yours, and this run can claim one from the new collection."
export var REASON_NEW_HOLDING_LINE = "This game's NFT moved to a new collection, so Logos Pioneers opens a new NFT holding for it. Your stored run record is kept, so it isn't paid for again."
export var REASON_NEW_HOLDING_NEW_RUN_LINE = "This game's NFT moved to a new collection, so Logos Pioneers opens a new NFT holding for it."

// The sheet's line on why it offers this NFT ("" when its headline says all).
export function reasonLine(reason) {
    var r = String(reason || "")
    if (r === "continue") return REASON_CONTINUE_LINE
    if (r === "upgrade") return REASON_UPGRADE_LINE
    if (r === "earlier_finisher") return REASON_EARLIER_FINISHER_LINE
    if (r === "stored_earlier") return REASON_STORED_EARLIER_LINE
    if (r === "earlier_clean") return REASON_EARLIER_CLEAN_LINE
    if (r === "moved") return REASON_MOVED_LINE
    if (r === "new_holding") return REASON_NEW_HOLDING_LINE
    if (r === "new_holding_new_run") return REASON_NEW_HOLDING_NEW_RUN_LINE
    return ""
}


// What the start is asked for when the sheet's Claim is pressed: LNS Browser's params and the
// NFT the sheet offered (0.8.1: the core starts only that one).
export function startArgs(params, quote) {
    var p = params || {}
    var out = {}
    for (var k in p) {
        if (Object.prototype.hasOwnProperty.call(p, k)) out[k] = p[k]
    }
    out.nft = quote && quote.nft === "completion" ? "completion" : "finisher"
    return out
}
// The first quote may wait for the helper to be set up (retry_soon) and for the referee (0.8.2).
export var CHECKING_LINE = "Checking this run… The first time can take up to a minute."
export var STARTING_LINE = "Starting your claim…"
export var SHEET_WAITED_LINE = "Logos Pioneers waited 9 minutes for you to press Claim, so nothing was claimed."
// Under a sheet whose request was answered ok: false (a refusal, Cancel or the 9 minutes):
// LNS Browser hears one answer per request, so this sheet can't claim any more (0.7.2).
export var ENDED_LINE = "Nothing was paid, and this request has ended. To claim, press claim again on the game's finish screen in LNS Browser."
export var FAUCET_SENT_LINE = "Test LEZ is on its way. Claim turns on by itself once it arrives."
// A request answered before Logos Pioneers could read its saved claims (the core didn't answer):
// part of it may have been paid for, so it is never told "refused" (0.7.2).
export var UNSURE_LINE = "Logos Pioneers couldn't check this claim just now. If you claimed it before, it goes on from Logos Pioneers → Collections: nothing is paid twice."
export var SHEET_WHERE_LINE = "Your NFT goes to a new account in this Pioneers wallet and shows under Your copies."

// A game NFT claim needs no proving tools (0.8.2): the helper that comes with Logos Pioneers
// sends its run record and holding with pinned fees, without simulating them first. An older
// helper is refused at the quote and the start with the core's own words.

// The saved claim of `gameId` in the core's claims list, or null.
export function findClaim(claims, gameId) {
    var list = Array.isArray(claims) ? claims : []
    var g = String(gameId || "").trim().toLowerCase()
    if (g === "") return null
    for (var i = 0; i < list.length; i++) {
        var c = list[i] || {}
        if (String(c.game_id || "").toLowerCase() === g) return c
    }
    return null
}

// Answer states (0.7.2, agreed with LNS Browser). `ok: true` is one of the first four: once
// anything was spent or sent (the run record's upload, the holding, the referee asked), the
// claim is never answered as refused. `ok: false` only when nothing was started.
export var STATE_WORKING = "working"
export var STATE_VERIFIED = "verified"
export var STATE_SENT = "sent"
export var STATE_LANDED = "landed"
export var STATE_REFUSED = "refused"
export var STATE_CANCELLED = "cancelled"
var OK_STATES = [STATE_WORKING, STATE_VERIFIED, STATE_SENT, STATE_LANDED]
var NOT_OK_STATES = [STATE_REFUSED, STATE_CANCELLED]

// `claims` with `claim` (a full claim from the core, as `finisher("status")` gives it) in place
// of its game's saved claim, or added first when the list has none (0.8.2). The claims card
// then says what the sheet says at once, without waiting for the next claims list.
export function withClaim(claims, claim) {
    var list = Array.isArray(claims) ? claims : []
    var c = claim && typeof claim === "object" ? claim : null
    var g = c ? String(c.game_id || "").trim().toLowerCase() : ""
    if (g === "") return list
    var out = []
    var found = false
    for (var i = 0; i < list.length; i++) {
        if (list[i] && String(list[i].game_id || "").toLowerCase() === g) {
            if (!found) out.push(c)
            found = true
        } else out.push(list[i])
    }
    return found ? out : [c].concat(out)
}

// `claims` with the saved claim of `gameId` changed by `change` (some fields only, such as a
// finished claim job's state, number and message), or as it was when the list has none (0.8.2).
export function patchClaim(claims, gameId, change) {
    var list = Array.isArray(claims) ? claims : []
    var old = findClaim(list, gameId)
    if (!old || !change || typeof change !== "object") return list
    var next = {}
    var k = Object.keys(old)
    for (var i = 0; i < k.length; i++) next[k[i]] = old[k[i]]
    var c = Object.keys(change)
    for (var j = 0; j < c.length; j++) {
        if (change[c[j]] !== undefined) next[c[j]] = change[c[j]]
    }
    // A copy seen on chain carries no referee note and offers no Try again.
    if (String(next.state || "") === STATE_LANDED) {
        next.note = ""
        next.can_retry = false
        next.lost = false
        next.unreachable = false
    }
    return withClaim(list, next)
}

// How long a claim seen accepted moments ago (a finished claim job, the referee's status) keeps
// its row against a claims list that doesn't show it yet (0.9): the core answers one call at a
// time, so a list asked before the change can arrive after it.
export var CLAIM_HOLD_MS = 60 * 1000

function claimRank(state) {
    var s = String(state || "")
    if (s === STATE_LANDED) return 3
    if (s === "sent") return 2
    if (s === "verified") return 1
    return 0
}

// `claims` with the saved claim of `gameId` changed by `change`, or, when the list has none yet
// (a first claim of the game, its list read before it started), a new one from `base`
// ({title, completion}) and `change` (0.9): its row shows the moment the referee accepts, not
// once a later claims list gets through.
export function upsertClaim(claims, gameId, change, base) {
    var list = Array.isArray(claims) ? claims : []
    if (findClaim(list, gameId)) return patchClaim(list, gameId, change)
    var g = String(gameId || "").trim().toLowerCase()
    if (g === "" || !change || typeof change !== "object") return list
    var b = base && typeof base === "object" ? base : {}
    var next = { game_id: g, title: typeof b.title === "string" ? b.title : "", completion: b.completion === true, note: "" }
    var c = Object.keys(change)
    for (var j = 0; j < c.length; j++) {
        if (change[c[j]] !== undefined) next[c[j]] = change[c[j]]
    }
    next.game_id = g
    return withClaim(list, next)
}

// The core's claims list `incoming`, keeping each claim of `local` whose game is in `held`
// ({game id: true}, the claims seen accepted moments ago) where the list doesn't show it yet or
// shows it at an earlier state (0.9): its row never goes away and comes back.
export function mergeClaims(local, incoming, held) {
    var out = Array.isArray(incoming) ? incoming : []
    var h = held && typeof held === "object" ? held : {}
    var mine = Array.isArray(local) ? local : []
    for (var i = 0; i < mine.length; i++) {
        var c = mine[i] || {}
        var g = String(c.game_id || "").toLowerCase()
        if (g === "" || h[g] !== true || !acceptedState(c.state)) continue
        var theirs = findClaim(out, g)
        if (!theirs || claimRank(theirs.state) < claimRank(c.state)) out = withClaim(out, c)
    }
    return out
}

// Whether the core's `claim` (from finisher("status")) is new to `claims` or in another state.
export function claimStateChanged(claims, claim) {
    var c = claim && typeof claim === "object" ? claim : null
    if (!c) return false
    var old = findClaim(claims, c.game_id)
    return !old || String(old.state || "") !== String(c.state || "")
}

// Right-to-left and other direction controls (U+061C, U+200E/F, U+202A-E, U+2066-9): a title
// or app name with them could show reversed or run into the words around it (0.7.2).
export function stripBidi(text) {
    var s = String(text || "")
    var out = ""
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c === 0x061C || c === 0x200E || c === 0x200F || (c >= 0x202A && c <= 0x202E) || (c >= 0x2066 && c <= 0x2069)) continue
        out += s.charAt(i)
    }
    return out
}

function shownText(text, maxLen) {
    return cleanText(stripBidi(text), maxLen)
}

// The words on a Finisher (or Completion, 0.8.1) collection instead of a Claim button.
// `elsewhere`: the game is another app's (Parallel Shelf's darts); the collection's words say where.
export function finishToEarnLine(title, completion, elsewhere) {
    var t = shownText(title, 64)
    return "Finish " + (t !== "" ? t : "this game") + (completion === true ? " without Continue" : "")
        + (elsewhere === true ? "" : " in LNS Browser") + " to earn one"
}

// A collection with a minter whose game isn't known (listed by its creator, not by the referee).
export var MINTER_ONLY_LINE = "Copies are printed by its minter, so it can't be claimed here."

// 0.9.0: a game that needs a newer Logos Pioneers to claim (as the core's words), and a game's
// earlier Finisher collection, shown because this wallet holds a copy of it.
export var UPDATE_TO_CLAIM_LINE = "Update Logos Pioneers to claim this game's NFT."
export var EARLIER_COLLECTION_LINE = "This game's earlier collection. New copies are claimed from its new one."

// How a game's collection says it is earned (`finisher` as mergeCollectionsList gives it), or
// MINTER_ONLY_LINE for a minter's collection with no game.
export function earnLine(finisher) {
    var f = finisher && typeof finisher === "object" ? finisher : null
    if (!f) return MINTER_ONLY_LINE
    if (f.earlier === true) return EARLIER_COLLECTION_LINE
    if (f.updateNeeded === true) return UPDATE_TO_CLAIM_LINE
    return finishToEarnLine(f.title, f.completion, f.elsewhere)
}

// Who asked, as Basecamp names the app (shown on the sheet; never acted on).
export function askedByLine(requester) {
    var r = shownText(appTitle(requester), 64)
    return "Asked by " + (r !== "" ? r : "another app") + " in Basecamp"
}

export function sheetTitle(title, completion) {
    var t = shownText(title, 64)
    return "Claim your " + nftWord(completion) + " NFT for " + (t !== "" ? t : "this game")
}

// The sheet's title before the run is read (0.8.1): which NFT it earns isn't known yet.
export function checkingTitle(title) {
    var t = shownText(title, 64)
    return "Claim your NFT for " + (t !== "" ? t : "this game")
}

function plainCount(n) {
    return formatNumber(Math.max(0, Math.floor(Number(n) || 0)))
}

// Checks the intent's params in the app before the core is asked (the core checks them again).
// Returns "" when they can go on, else the plain sentence to answer with.
export function checkParams(params) {
    var p = params || {}
    if (typeof p !== "object") return "LNS Browser sent nothing Logos Pioneers can read."
    if (String(p.version || "") !== INTENT_VERSION) {
        return "LNS Browser asked in a way this Logos Pioneers doesn't know. Update Logos Pioneers and LNS Browser, then try again."
    }
    var replay = typeof p.replay === "string" ? p.replay : ""
    if (replay === "") return "LNS Browser sent no run record."
    if (replay.length > MAX_REPLAY_CHARS) {
        return "This run record is " + plainCount(replay.length) + " characters, over the "
            + plainCount(MAX_REPLAY_CHARS) + " Logos Pioneers can take, so it can't be claimed. A shorter run of the game can."
    }
    var gameId = String(p.game_id || "").trim().toLowerCase()
    if (!/^[0-9a-f]{32}$/.test(gameId)) return "LNS Browser sent no valid game id."
    var run = null
    try { run = JSON.parse(replay) } catch (e) { run = null }
    if (!run || typeof run !== "object" || Array.isArray(run)) return "The run record from LNS Browser isn't readable."
    if (String(run.game_id || "").trim() !== gameId) {
        return "The run record is for a different game than LNS Browser named, so it can't be claimed."
    }
    var rootKey = function(r) { return String(r || "").trim().replace(/^cid:\/\//, "") }
    if (rootKey(run.root) !== rootKey(p.game_root) || rootKey(p.game_root) === "") {
        return "The run record is for a different copy of the game than LNS Browser named, so it can't be claimed."
    }
    return ""
}

// A plain copy of the intent's params (only the six known strings).
export function plainParams(params) {
    var p = params || {}
    var out = {}
    var keys = ["version", "game_root", "game_id", "name", "title", "replay"]
    for (var i = 0; i < keys.length; i++) {
        var v = p[keys[i]]
        out[keys[i]] = typeof v === "string" ? v : (v === undefined || v === null ? "" : String(v))
    }
    return out
}

// The answer object LNS Browser reads (`res.data`): {ok, state, message, replay_cid, number},
// every field but `ok` a string. A state that doesn't fit `ok` is replaced by the plain one.
export function answer(ok, message, replayCid, state, number) {
    var good = ok === true
    var st = String(state || "")
    if (good && OK_STATES.indexOf(st) < 0) st = STATE_WORKING
    if (!good && NOT_OK_STATES.indexOf(st) < 0) st = STATE_REFUSED
    var n = Math.max(0, Math.floor(Number(number) || 0))
    return {
        ok: good,
        state: st,
        message: cleanText(message, 400) || (good ? "Done." : "Could not claim."),
        replay_cid: String(replayCid || ""),
        number: n > 0 ? String(n) : ""
    }
}

// The core's own `answer` object, checked and made plain; `fallback` ({ok, message, replayCid,
// state}) when the core sent none (an older core, or no answer at all).
export function fromCore(coreAnswer, fallback) {
    var a = coreAnswer
    if (a && typeof a === "object" && typeof a.ok === "boolean" && typeof a.message === "string") {
        return answer(a.ok, a.message, a.replay_cid, a.state, a.number)
    }
    var f = fallback || {}
    return answer(f.ok === true, f.message, f.replayCid, f.state, f.number)
}

function lez(raw) {
    return plainCount(raw) + " LEZ"
}

// Where a game claim quote gives what each part likely costs, beside its fee cap (core 0.7.0,
// jobs.rs): `costs.likely_storage`, `costs.likely_holding` and `costs.likely_total`, decimal
// strings like the caps, or null when the chain's base fees couldn't be read. `costs.at_most`
// is the cap the account must hold (the same as `costs.total`).
export var QUOTE_LIKELY = { object: "costs", prefix: "likely_", cap: "at_most" }

// What the quote says `key` (storage, holding or total) likely costs, or -1 when it doesn't
// say (the fees couldn't be read, or an older core).
export function likelyCost(quote, key) {
    var q = quote || {}
    var o = q[QUOTE_LIKELY.object]
    if (!o || typeof o !== "object") return -1
    var raw = o[QUOTE_LIKELY.prefix + key]
    if (raw === undefined || raw === null || String(raw) === "" || !/^[0-9]{1,24}$/.test(String(raw).trim())) return -1
    return Math.max(0, Number(raw))
}

// "about X (at most Y)" when the likely cost is below the cap, else "about Y" (the cap alone,
// as before the quote said a likely cost).
export function costWords(likely, cap) {
    var c = Math.max(0, Number(cap) || 0)
    if (likely >= 0 && likely < c) return "about " + lez(likely) + " (at most " + lez(c) + ")"
    return "about " + lez(c)
}

// The approval sheet's contents from a core quote. `quote` is {ok, title, account, balance,
// enough, costs: {storage, holding, total}, reuse_replay, replay_bytes, ...}. `liveBalance`
// (the main account's balance read since, as a string) shows what it holds now: after a
// payment the quote's own balance is old. Whether it holds enough stays the quote's.
export function sheetModel(quote, liveBalance, randomPictureDefinitions) {
    var q = quote || {}
    var costs = q.costs || {}
    var storage = Math.max(0, Number(costs.storage) || 0)
    var holding = Math.max(0, Number(costs.holding) || 0)
    var total = Math.max(0, Number(costs.total) || Number(costs[QUOTE_LIKELY.cap]) || (storage + holding))
    // What each part likely costs, when the quote says (0.9): "about X (at most Y)".
    var likelyStorage = likelyCost(q, "storage")
    var likelyHolding = likelyCost(q, "holding")
    var likelyTotal = likelyCost(q, "total")
    var lines = []
    if (q.reuse_replay === true) {
        lines.push({ label: "Run record", value: "already stored: nothing to pay" })
    } else if (q.finish_earlier === true) {
        // An earlier run of this game was being stored: that one is finished, never a second
        // record paid for (0.7.2).
        lines.push({ label: "Run record", value: likelyStorage >= 0
            ? costWords(likelyStorage, storage) + ", to finish storing your earlier run"
            : "about " + lez(storage) + " at most, to finish storing your earlier run" })
    } else {
        lines.push({ label: "Run record", value: likelyStorage >= 0
            ? costWords(likelyStorage, storage) + " to store its " + plainCount(q.replay_bytes) + " bytes"
            : "about " + lez(storage) + " to store it (" + plainCount(q.replay_bytes) + " bytes)" })
    }
    if (holding > 0) {
        lines.push({ label: "NFT holding", value: costWords(likelyHolding, holding) + " to open it" })
    } else {
        lines.push({ label: "NFT holding", value: "already open: nothing to pay" })
    }
    lines.push({ label: "Total", value: total > 0 ? costWords(likelyTotal, total) : "nothing to pay" })
    var known = q.balance !== undefined && q.balance !== null && String(q.balance) !== ""
    var bal = known ? Math.max(0, Number(q.balance) || 0) : 0
    var tooLittle = known && bal < total
    var live = liveBalance !== undefined && liveBalance !== null && String(liveBalance) !== ""
        && isFinite(Number(liveBalance))
    var shownBal = live ? Math.max(0, Number(liveBalance) || 0) : bal
    var accountLine = "Main Pioneers account " + shortAccount(q.account)
        + (known || live ? " · holds " + lez(shownBal) : "")
    var shortLine = ""
    if (tooLittle) {
        // What it holds now (read again while the sheet shows, 0.7.2).
        shortLine = "Your Pioneers account holds " + lez(shownBal) + "; this needs about " + lez(total)
            + ". Get test LEZ first: Claim turns on by itself once it arrives."
    } else if (!known) {
        shortLine = "Could not read your balance just now. If the claim stops for lack of LEZ, get test LEZ and press Try again: nothing is paid twice."
    }
    var completion = q.nft === "completion"
    return {
        title: sheetTitle(q.title, completion),
        completion: completion,
        nft: nftWord(completion) + " NFT",
        reasonLine: reasonLine(q.reason),
        noteLine: sheetNoteLine(completion, randomPictureQuote(q, randomPictureDefinitions)),
        account: stripPrefix(q.account),
        accountLine: accountLine,
        lines: lines,
        total: total,
        // What it likely costs (-1 when the quote doesn't say); whether it holds enough stays the cap's.
        likelyTotal: likelyTotal >= 0 && likelyTotal < total ? likelyTotal : -1,
        needsMore: tooLittle,
        shortLine: shortLine,
        description: cleanText(q.collection && q.collection.description, 280)
    }
}

// The line under the sheet while the claim job runs, from its step.
export function stepLine(step, words) {
    var st = String(step || "")
    if (st === "checking") return "Checking the game with the referee…"
    if (st === "storing") return "Storing your run record…"
    if (st === "holding") return "Opening your NFT holding…"
    if (st === "asking") return "The referee is replaying your run…"
    return cleanText(words, 220) || "Working…"
}

// Whether a job result means the referee accepted (the Browser is answered then).
export function acceptedState(state) {
    var s = String(state || "")
    return s === "verified" || s === "sent" || s === "landed"
}

// The saved claims the claims card shows (0.8.1): all but the ones that landed, which show in
// Your copies. Running, waiting, refused and failed claims stay, with their Try again. Only what
// the card shows: the claims themselves (finClaims) still answer LNS Browser and the sheet.
export function shownClaims(claims) {
    var list = Array.isArray(claims) ? claims : []
    var out = []
    for (var i = 0; i < list.length; i++) {
        if (list[i] && String(list[i].state || "") !== STATE_LANDED) out.push(list[i])
    }
    return out
}

// What a held copy of a game's collection is for, in the item view (0.8.1). `finisher` is a
// collection row's `finisher` ({title, completion}); "" when the collection is no game's.
export function copyKindLine(finisher) {
    if (!finisher || typeof finisher !== "object") return ""
    var t = shownText(finisher.title, 64) || "this game"
    if (finisher.completion === true) {
        return "A Completion NFT, printed by the referee for finishing " + t
            + " without Continue. The referee replayed the run to check the character, score and time on it."
    }
    return "A Finisher NFT, printed by the referee for finishing " + t + (finisher.elsewhere === true ? "." : " in LNS Browser.")
}

// The heading over the saved claims: as in 0.8.0, unless one is for a Completion NFT (0.8.1).
export function claimsHeading(claims) {
    var list = Array.isArray(claims) ? claims : []
    for (var i = 0; i < list.length; i++) {
        if (list[i] && list[i].completion === true) return "Your game NFT claims"
    }
    return "Your Finisher claims"
}

// One saved claim as a row in "Your Finisher claims".
export function claimRow(c) {
    var x = c || {}
    var title = shownText(x.title, 64) || "this game"
    var state = String(x.state || "")
    var n = Math.max(0, Math.floor(Number(x.number) || 0))
    var what = nftWord(x.completion === true)
    var line = ""
    var tone = "dim"
    if (state === "landed") {
        line = n > 0 ? "You hold " + what + " NFT #" + n + "." : "You hold its " + what + " NFT."
        tone = "good"
    } else if ((state === "verified" || state === "sent") && x.unreachable === true) {
        // Its last check got no answer: never "on its way" as if all were well (0.7.2).
        line = "Verified, but the referee couldn't be reached just now to say where your " + what + " NFT is. Press Check now in a few minutes."
        tone = "pending"
    } else if ((state === "verified" || state === "sent") && x.lost === true) {
        line = "Verified, but the referee no longer has your claim. Logos Pioneers is sending it again: nothing is paid again."
        tone = "pending"
    } else if (state === "verified" || state === "sent") {
        // One line, the newest state (0.9), as on the sheet: the referee's own note on where the
        // copy is (or why its print keeps failing) when it has one, else "Verified".
        line = cleanText(x.note, 300)
            || (n > 0 ? "Verified. " + what + " NFT #" + n + " is on its way." : "Verified. Your " + what + " NFT is on its way.")
        tone = "pending"
    } else {
        line = cleanText(x.message, 300) || "Not finished yet."
        tone = x.can_retry === true ? "pending" : "dim"
    }
    return {
        gameId: String(x.game_id || ""),
        title: title,
        completion: x.completion === true,
        line: line,
        tone: tone,
        canRetry: x.can_retry === true && !acceptedState(state),
        onItsWay: state === "verified" || state === "sent",
        lost: x.lost === true && (state === "verified" || state === "sent"),
        // Its last check got no answer: Check now shows even while it is watched (0.7.2).
        unreachable: x.unreachable === true && (state === "verified" || state === "sent")
    }
}

// The sheet's one line for a claim on its way, from the core's status (0.9): the referee's own
// note when it has one ("…being printed on chain"), the newer word on where the copy is, else
// the core's message. Never both: the two read as two answers at once.
export function onItsWayLine(claim) {
    var c = claim && typeof claim === "object" ? claim : {}
    return cleanText(c.note, 300) || cleanText(c.message, 300) || claimRow(c).line
}

// The game's name from the core's claims reply (0.7.2): its saved claim's title, else the
// referee's last list (`titles`, by game id); "" when neither names it. For the headline of a
// sheet refused before its quote.
export function knownTitle(claims, titles, gameId) {
    var g = String(gameId || "").trim().toLowerCase()
    if (g === "") return ""
    var list = Array.isArray(claims) ? claims : []
    for (var i = 0; i < list.length; i++) {
        var c = list[i] || {}
        if (String(c.game_id || "").toLowerCase() === g && typeof c.title === "string" && c.title !== "") return shownText(c.title, 64)
    }
    var t = titles && typeof titles === "object" ? titles[g] : ""
    return typeof t === "string" ? shownText(t, 64) : ""
}

// What a game's saved claim answers while Logos Pioneers is busy with another sheet or claim
// (0.7.2), from the core's claims list: its own state once accepted, "working" once anything was
// paid for it; null when nothing was (it may be told to wait).
export function savedAnswer(claims, gameId) {
    var list = Array.isArray(claims) ? claims : []
    var g = String(gameId || "").trim().toLowerCase()
    if (g === "") return null
    for (var i = 0; i < list.length; i++) {
        var c = list[i] || {}
        if (String(c.game_id || "").toLowerCase() !== g) continue
        // The core's own answer for it (null: nothing was paid for it).
        if (c.answer !== undefined) {
            var a = c.answer
            if (a && typeof a === "object" && a.ok === true && typeof a.message === "string") {
                return answer(true, a.message, a.replay_cid, a.state, a.number)
            }
            return null
        }
        // An older core's row (no answer of its own): what it shows is enough to tell.
        if (acceptedState(c.state)) return answer(true, c.message, c.replay_cid, c.state, c.number)
        if (c.holding_open === true || String(c.replay_cid || "") !== "") {
            return answer(true, LEFT_PAID_LINE, c.replay_cid, STATE_WORKING, 0)
        }
        return null
    }
    return null
}
