// SPDX-License-Identifier: MIT OR Apache-2.0
// Stub Basecamp bridge so `Main.qml` loads and renders every screen state in plain `qml`
// without Basecamp or a live chain (e.g. set `stubMode` to: "empty", "funded", "claimed",
// "entered", "entered_pioneer_name", "names_wallet", "not_deployed", "prover_missing",
// "room_full", "first_line_done", "claim_running_shield", "claim_running_prove",
// "claim_done", "room_closed_share", "syncing" (the wallet exists, its first sync with the
// testnet is still running, and room reads have not answered yet), or "entered_copied" (entered,
// and the optional Share on X post was already copied, as after a restart).
// Pure QML-safe (Qt 6.9.2 / 6.11 V4) JavaScript.

import * as Codec from "./pioneers_codec.mjs"
import * as Verify from "./verify.mjs"
import { stubArtPixels, stubCompletionPixels, stubCopyArtPixels } from "./stub_art_pixels.mjs"
import { STUB_PORTRAITS, STUB_PORTRAITS_SEED, STUB_SAVE_12 } from "./stub_portraits.mjs"
import { STUB_ANIM_URIS, STUB_ANIM_PIXELS } from "./stub_anim_pixels.mjs"
import { b64encode } from "./chunk.mjs"

var STUB_PUB = "BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH"
var STUB_PUB_INIT_KEY = "001111111111111111111111111111111111111111111111111111111111111111"
var STUB_PRIV = "7hKAsv9WkB4Midctxxv5bppmyedBgM89FqGAuu1AZroi"
var STUB_NAMES_PUB = "eeqJ2zdj2usZ7BZRFFoVnb4c5bwizaomERtu6kftE8G"
var STUB_NAMES_PRIV = "6fh2cp2gE5Whr7N8GLcdh6smYYKkNpRoRB9PzC7sjqLG"
var STUB_OTHER_1 = "4dpBX5AUouGXvRheG2bDmuMNDMiVsLwXh1tenYbVS4BH"
var STUB_OTHER_2 = "GNpvHUysteEUvNMPqLt3LNhyfpdyDmHF7oYtdx6uAy8t"
var STUB_OTHER_3 = "9XuNhcevJC8jh14aaHavtwVJPfGCKdWdpu62m5DEqE6b"
var STUB_OTHER_4 = "DBsDMikoWrG3XNycqcDCHKCzezk3AGATirxnrsejxukw"
var STUB_MINT = "FAnREHctQDkcrUZfFY5Y8ZAWhuafeyb3Fq825RK1uwLn"
var STUB_ROOM = "GpZ7aUR7bMARyUQgE5C3P4Jo8H1SQSMWN6BezRhphWrb"
var STUB_COL = "B2e1gwSF9xviUUVPihGrt6ELmATiFnSMWp86RTbDijMH"
var STUB_NFT = "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w"
var STUB_GATE = "2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je"
var STUB_GATE_IMAGE_ID = "614b3d674c522c3034666e99a789c655531570334f9ce3d25f6941032cc63c1d"
var STUB_SUBMISSION_ID = "a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa"
var STUB_ZONE_ID = "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb"
var STUB_CHANNEL = "0404040404040404040404040404040404040404040404040404040404040404"
var STUB_SLOT = "438e21170ab72c8dbd30810db869705200a6bece732c585481340369e72f7dbf"
var STUB_SLOT_2 = "730c92301cbd4ef57b1ee4f8a45ab35f6ff396e0f23be7ab0b09fc152857e69f"
var STUB_SLOT_3 = "f951b2d2143e4b407da8f02b0a67b61bd388bd6553647e74edcdb653a4618bd6"
var STUB_SLOT_4 = "11fab4344b0acd4a57368ff1cced88e0ffc2bdf74abb99a891ad815b7b8a0cab"
var STUB_TX = "a83aee10e7d635a1f277423573d8e2a1d6e160109b69740ae282b383537094c5"
var STUB_ART_CID = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw"
var STUB_COL_CFG_1 = "6zUL7Z7LoFk6cNXqVHY25pVrDzazwx5ugrSUFJU2CdoS"
var STUB_COL_DEF_1 = "D5S7r7ujRS4CEGHnaQCoxnAwSUVqdnjdvrUzGju8oy9m"
var STUB_COL_CFG_2 = "8pen1bv4Fbw6rQGmh87iV9hHJmbWWWLJr4qPfZ9iz6yN"
var STUB_COL_DEF_2 = "Gx5gJVfuep7gRyArixhXcpzG3jmHrDrrHNuqbQNRz6dF"
var STUB_COL_CFG_3 = "6QbJ6jGm17VoN86f6BuNfBsGvJ8gC6P7ajwxasUJ2gZd"
var STUB_COL_DEF_3 = "5CURGmKwANGDncaE8RKifZTr7PXamM2WZULEPmtb2C9y"
var STUB_HOLDING_1 = "FtmNjUkTMD35UFqKpiCgqU1HspNJFGupGgzTUwU6WSpY"
var STUB_HOLDING_2 = "Etv9jNGLgtjznwn9WjEkic8xEc2eTy8zzQq5WC4MbmYX"
var STUB_COL_CFG_NEW = "86b3wUJ3FiQmBz7UzxYkS3rn9tKgxnWoxdeCp9YHhaUV"
var STUB_COL_DEF_NEW = "4Ss5JMkXAD9Z7cktFEdrqeMuT6jGMF1pVozTyPHZ6zT4"
var STUB_HOLDING_3 = "BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH"
// A one-picture-per-copy list (stub): cover = picture 1, cid_pixels("#N") = picture N.
var STUB_LIST_CID = "cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5"
// Finisher NFTs (0.7.2): the Gauntlet Run Finishers collection (mint v3, printed by the referee).
var STUB_FIN_CFG = "5rgtCwddmHHBQUGVx4urwegDGtBundP7Qca8y99LHHSX"
var STUB_FIN_DEF = "8txFF6wdRoe529AWqUGbH6Z2cF3xeTJ2pNZ8SuUALeGz"
var STUB_REFEREE = "2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD"
var STUB_FIN_HOLD = "GNpvHUysteEUvNMPqLt3LNhyfpdyDmHF7oYtdx6uAy8t"
var STUB_GAME_ID = "fe1ceb2d5b6231c208f69ac7aabaf102"
var STUB_GAME_ROOT = "zz3MgqSM55CSwxPKiY3hPB534ZP2cnf5SNqKVtssaFuzPyNJiVv9p"
var STUB_FIN_DESCRIPTION = "For everyone who finishes Gauntlet Run (lns://gauntletrun) in LNS Browser. Copy number = finish order."
var FINISHER_MODES = ["finisher-list", "finisher-sheet", "finisher-sheet-short", "finisher-claiming",
    "finisher-accepted", "finisher-landed", "finisher-refused", "finisher-too-long", "finisher-retry",
    "finisher-duplicate", "finisher-stopped", "finisher-root-refused", "finisher-ended", "finisher-already",
    "finisher-unreachable",
    "completion-copy", "completion-sheet", "completion-continue"]
// Completion NFTs (0.8.1), with Santa Run's two collections as on the official testnet:
// "completion-copy" holds both NFTs (the Completion copy shows the run's character, score, time
// and lives lost); "completion-sheet" is the sheet for a run without Continue (the Completion
// NFT); "completion-continue" the sheet for a run with Continue (the Finisher NFT, and why).
var COMPLETION_MODES = ["completion-copy", "completion-sheet", "completion-continue"]
var STUB_SANTA_GAME_ID = "dfb2ccd1339fafc10196520a6a6b31a4"
var STUB_SANTA_ROOT = "zz3MgqSM57PweTLYCumxpZFEA2osLwpd5NpugVF5413CVxDNznaZC"
var STUB_SANTA_FIN_CFG = "9yjzHJBrrmurM22tvVG7NGAZYsh28yxd1zKhaHDDf5vX"
var STUB_SANTA_FIN_DEF = "r5ZgjoemqKexyehEA8FxJUuG3yByHAP7Rqhz7YKi29g"
var STUB_CMP_CFG = "7AqYKzSyprCQsza39wT2vbMsUthP7MDEvvWWuQyJKT7Y"
var STUB_CMP_DEF = "GMXMrzxPGUChufZjTKQoCxQpPxHAGeMtqnhGnwow4sgo"
var STUB_CMP_HOLD = "AwtAn33aoRQbNjT4CMHc7djkzpJ6QUq1srjj4CjcJLUv"
var STUB_MINT_V4 = "2FrbT6PkM9En9ZkYV8CYxVwNXRRqibEsKvnv1PmXngP9"
var STUB_CMP_PICTURE = "cid://zz3MgqSM5AH2jidPakyHUtFB4uzGpsT6sWvjSibMWkRmWpSSY2a9k"
var STUB_CMP_DESCRIPTION = "For finishing Santa Run (lns://santarun) on three lives, with no Continue. Each copy keeps its character, score and time, checked by replaying the run."
var STUB_SANTA_FIN_DESCRIPTION = "For everyone who finishes Santa Run (lns://santarun) in LNS Browser. Copy number = finish order."
// The core's note view of the live Santa Run Completion copy #1.
var STUB_CMP_NOTE = { game: "santarun", character: "Elf", picture: STUB_CMP_PICTURE, score: "9970",
    time: "8:32.25", time_ms: "512250", lives: "9", lives_lost: "0",
    replay: "cid://zz3MgqSM4yjSNfRrxaXMZxMWBzk9negaamJKbSycaiuzB8C91yQBn" }
// The item and collection views (0.8.1): Your copies as a grid ("copies-grid"), the item view of
// a Completion copy ("copy-view") and of a Finisher copy ("copy-view-finisher"), and the collection
// view of Santa Run Completion with the referee's list ("collection-view-completion"), of a
// per-copy collection ("collection-view-percopy"), of Santa Run Completion when the list can't be
// read ("collection-view-nolist"), and of a plain collection ("collection-view-other"). The
// holdings, pictures and runs are made up: only their shape is the referee's.
var VIEW_MODES = ["copies-grid", "copy-view", "copy-view-finisher", "collection-view-completion",
    "collection-view-percopy", "collection-view-nolist", "collection-view-other",
    "copies-grid-anim", "copy-view-anim", "collection-view-anim",
    "copies-grid-rows", "copy-view-rows", "collection-view-rows",
    "copies-random", "copy-view-random", "copy-view-drawing",
    "copy-send", "copy-send-refused", "copy-send-confirm", "copy-send-short", "copy-sending", "copy-sent"]
// A game NFT with labelled rows (0.9.0): Parallel Shelf Darts' Finisher collection under mint v4
// (its copies keep the referee's note v2), its earlier mint v3 collection (shown as earlier: a
// copy of it is held), Your copies, the item view of a copy with rows and the referee's list.
// The rows are the referee's note for a 501 game (the first copy's are a real copy's on the
// testnet); the other holdings are made up.
var ROWS_VIEW_MODES = ["copies-grid-rows", "copy-view-rows", "collection-view-rows"]
var STUB_DARTS_GAME_ID = "5f0c2a9e7d3b4e61a8c4f2d19b6e0a37"
var STUB_DARTS_CFG = "6Xfx2wrjHuifg4vRS2komV6xos58voJrJZ6bqPDdeY3n"
var STUB_DARTS_DEF = "E1zTKGY4YAiyuKW5Ss33aXFRsGWm9sQdW6ZS5svfG3Wd"
var STUB_DARTS_OLD_CFG = "7MTJ6y94KtdcJF9JNz8m3KVs9e5Xt9Uvq8VNHHJmgheD"
var STUB_DARTS_OLD_DEF = "3SwtdkTy1PksGWhNGv9bS5nXiGZiHYopGgFJ9fL2EuK5"
var STUB_DARTS_HOLD_1 = "iru9UFgRbr1GQkcouM2n2yowpj4rjssWu3FSjPoQSB9"
var STUB_DARTS_HOLD_2 = "4dWq8vK2nTzR6yHcP3mXbJ9sLfA7eGuN5oVtYkC1hZiQ"
var STUB_DARTS_HOLD_3 = "8pLkS3fR7wQxN2vHcT6mYbG9dJ4aE5uZ1oKtVnC8hXiB"
var STUB_DARTS_OLD_HOLD = "Fvh5eCsYpvNwV6uw1bPJZiTMAcx9fZo6XrdzKiGmtk5m"
var STUB_DARTS_DESCRIPTION = "Win a game of darts against Bagira in Parallel Shelf."
function stubDartsRows(from, bagira, darts) {
    return [["Game", String(from)], ["Score", from + " to " + bagira], ["Darts", String(darts)]]
}
var STUB_DARTS_PRINTED = [
    { number: "1", holding: STUB_DARTS_HOLD_1, rows: stubDartsRows(501, 156, 9), block: "31575" },
    { number: "2", holding: STUB_DARTS_HOLD_2, rows: stubDartsRows(301, 188, 7), block: "31590" },
    { number: "3", holding: STUB_DARTS_HOLD_3, rows: stubDartsRows(501, 41, 12) }
]
// Animated pictures and traits (0.8.2): the same screens with Santa Run Christmas's 40 × 40
// animated pictures (stub_anim_pixels.mjs, from the core) and their scene, hat, outfit and number.
// The Completion collection's own picture animates too; copy #5 is an older copy with no traits.
var ANIM_VIEW_MODES = ["copies-grid-anim", "copy-view-anim", "collection-view-anim"]
var STUB_VIEW_HOLD_CMP = "Hz5YW52zP9kD8z5pjAKDvkKCcg7JrHz6u8KPHzNXnXHZ"
var STUB_VIEW_HOLD_FIN = "9ywrwM3ceoWHDiRRS5tMpsjuUcfHZg5MLHpp4Bmg1f4Y"
var STUB_VIEW_HOLD_1 = "HGzkV5FHeQKyMjsxUdosiGmPmVpV2DjfRA5Z67Vbfxhj"
var STUB_VIEW_HOLD_2 = "GbQTbPUjKSdKRRMxxTE9jW5KdwrDTXvwefPFZCri4j3y"
var STUB_VIEW_HOLD_3 = "AN51pcFuaYMjZu3ui9FhPsvnwS332voB6QuFPKU34ooY"
var STUB_VIEW_HOLD_5 = "7VDhpMhhRK579DAtb1ktUXpXNB2DdBUz7fV3Pig5gPAN"
var STUB_VIEW_PIC_ELF = "cid://zz3MgqSM59wAm7VKqCT8CQo87ZXtoM4RLCVeCtwZQdL5xSjtJUDLb"
var STUB_VIEW_PIC_CLAUS = "cid://zz3MgqSM5AiJL78rovSLLnKu3Wm2N6Gh9D5JvvYZs2yy3R5EQELkh"
var STUB_VIEW_PIC_SANTA = "cid://zz3MgqSM53fgfFUtES2ANi1NzUVfsx4Eno9Ymn2q8AgQD4is7cxxc"
var STUB_VIEW_PIC_ELF_2 = "cid://zz3MgqSM51h39PKDHTz2CGkXigGeFgq3ZkSeC6Ry659AsMQKihQTm"
var STUB_VIEW_PIC_CLAUS_2 = "cid://zz3MgqSM5BHTyQ1BUb7iAfDL3A2sttn72a4zcqGrDvKD7RxbKSB11"
var STUB_VIEW_REPLAY = "cid://zz3MgqSM4wRykiwzqigi3fjPPiSuMhtcCexD5iA2KFKiRde2Yv78H"
// Each made-up picture as the stub draws it (a palette of the stub elf).
var STUB_VIEW_PICTURE_LOOKS = {}
STUB_VIEW_PICTURE_LOOKS[STUB_VIEW_PIC_ELF] = "elf"
STUB_VIEW_PICTURE_LOOKS[STUB_VIEW_PIC_ELF_2] = "elf"
STUB_VIEW_PICTURE_LOOKS[STUB_VIEW_PIC_CLAUS] = "claus"
STUB_VIEW_PICTURE_LOOKS[STUB_VIEW_PIC_CLAUS_2] = "claus"
STUB_VIEW_PICTURE_LOOKS[STUB_VIEW_PIC_SANTA] = "santa"
// The core's note view of the held Completion copy #4 (made up).
var STUB_VIEW_NOTE = { game: "santarun", character: "Elf", picture: STUB_VIEW_PIC_ELF_2, score: "9840",
    time: "8:41.62", time_ms: "521620", lives: "8", lives_lost: "1", replay: STUB_VIEW_REPLAY }
// The core's answer to finisher `copies` for Santa Run in these screens (made up).
function stubPrintedCopy(number, holding, character, picture, score, time, timeMs, lost) {
    return { number: String(number), holding: holding, character: character, picture: picture,
        score: String(score), time: time, time_ms: String(timeMs), lives_lost: String(lost) }
}
// The core's views give the traits a copy has (none on an older copy).
function withTraits(o, scene, hat, outfit, no) {
    var out = {}
    var ks = Object.keys(o)
    for (var i = 0; i < ks.length; i++) out[ks[i]] = o[ks[i]]
    var t = { scene: scene, hat: hat, outfit: outfit, no: no }
    var tk = Object.keys(t)
    for (var j = 0; j < tk.length; j++) if (t[tk[j]] !== "") out[tk[j]] = t[tk[j]]
    return out
}
var STUB_VIEW_PRINTED = [
    stubPrintedCopy(1, STUB_VIEW_HOLD_1, "Elf", STUB_VIEW_PIC_ELF, 9910, "8:29.40", 509400, 0),
    stubPrintedCopy(2, STUB_VIEW_HOLD_2, "Mrs. Claus", STUB_VIEW_PIC_CLAUS, 9880, "8:52.08", 532080, 0),
    stubPrintedCopy(3, STUB_VIEW_HOLD_3, "Santa", STUB_VIEW_PIC_SANTA, 9990, "9:04.55", 544550, 2),
    stubPrintedCopy(4, STUB_VIEW_HOLD_CMP, "Elf", STUB_VIEW_PIC_ELF_2, 9840, "8:41.62", 521620, 1),
    stubPrintedCopy(5, STUB_VIEW_HOLD_5, "Mrs. Claus", STUB_VIEW_PIC_CLAUS_2, 9990, "8:33.10", 513100, 0)
]
var STUB_ANIM_NOTE = withTraits({ game: "santarun", character: "Polo", picture: STUB_ANIM_URIS[1], score: "9840",
    time: "8:41.62", time_ms: "521620", lives: "8", lives_lost: "1", replay: STUB_VIEW_REPLAY }, "Santa's Workshop", "Blue", "Blue", "2")
var STUB_ANIM_PRINTED = [
    withTraits(stubPrintedCopy(1, STUB_VIEW_HOLD_1, "Cool Santa", STUB_ANIM_URIS[0], 9910, "8:29.40", 509400, 0), "Christmas Village", "Red", "Pink", "1"),
    withTraits(stubPrintedCopy(2, STUB_VIEW_HOLD_2, "Bone Santa", STUB_ANIM_URIS[2], 9880, "8:52.08", 532080, 0), "Moonless Night", "Red", "Purple", "3"),
    withTraits(stubPrintedCopy(3, STUB_VIEW_HOLD_3, "Green Elf", STUB_ANIM_URIS[3], 9990, "9:04.55", 544550, 2), "Pine Forest", "Pink", "Midnight", "5"),
    withTraits(stubPrintedCopy(4, STUB_VIEW_HOLD_CMP, "Polo", STUB_ANIM_URIS[1], 9840, "8:41.62", 521620, 1), "Santa's Workshop", "Blue", "Blue", "2"),
    withTraits(stubPrintedCopy(5, STUB_VIEW_HOLD_5, "Mrs. Claus", STUB_VIEW_PIC_CLAUS_2, 9990, "8:33.10", 513100, 0), "", "", "", "")
]
// The core's words when the referee's list can't be reached (finisher.rs COPIES_UNREACHABLE_WORDS).
var STUB_COPIES_UNREACHABLE = "The referee's list of printed copies couldn't be reached just now. Check your connection and press Refresh."

var STUB_SEND_TO = "AxZMcyHoFGtgzJg4a3PMR27XcNminaMe8iPWr6NT5wa9"
var STUB_SEND_LINK = "nft:DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w/" + STUB_CMP_DEF
var STUB_SEND_WAITS = "Sent, and not in a block yet. Don't send it again: this page shows when it has arrived."

// A copy of a random collection, as the core lists it (0.12.0; core 0.10.0).
function stubRandomCopy(holding, number, row, draw) {
    return { config: STUB_COL_CFG_2, definition: STUB_COL_DEF_2, name: "Skulls", uri: STUB_ART_CID, holding: holding, copy_number: number,
        tx: STUB_TX, block: 52114, records_copies: true, completion: null, random: true, row: row, piece: row === null ? null : "Skulls #" + (row + 1), draw: draw, verified_on_chain: true, unchecked: false }
}

// The held copy a view stub screen opens ("" for none).
export function stubViewHolding(mode) {
    var m = String(mode || "")
    if (m === "copy-view" || m === "copy-view-anim") return STUB_VIEW_HOLD_CMP
    // Random collections (0.12.0): a copy that is drawn, and one that isn't yet.
    if (m === "copy-view-random") return STUB_HOLDING_1
    if (m === "copy-view-drawing") return STUB_HOLDING_3
    if (m === "copy-view-finisher") return STUB_VIEW_HOLD_FIN
    if (m === "copy-view-rows") return STUB_DARTS_HOLD_1
    // Sending a copy (0.11.0): the first step, a refused account, the confirm, a balance short of
    // the fee, one on its way, and one that arrived.
    if (m.indexOf("copy-send") === 0 || m === "copy-sent") return STUB_VIEW_HOLD_CMP
    return ""
}

// The account the send screens have pasted, "" to stay at the first step.
export function stubSendTo(mode) {
    var m = String(mode || "")
    return m === "copy-send-refused" || m === "copy-send-confirm" || m === "copy-send-short" || m === "copy-sent" ? "Public/" + STUB_SEND_TO : ""
}

// The collection a view stub screen opens ("" for none).
export function stubViewConfig(mode) {
    var m = String(mode || "")
    if (m === "collection-view-completion" || m === "collection-view-nolist" || m === "collection-view-anim") return STUB_CMP_CFG
    if (m === "collection-view-percopy") return STUB_COL_CFG_NEW
    if (m === "collection-view-other") return STUB_COL_CFG_1
    if (m === "collection-view-rows") return STUB_DARTS_CFG
    return ""
}

// "add-form-prover" / "add-resume-prover" / "collections-prover" (0.8.0): Collections screens
// without the proving tools; the stub's start refuses a create or claim with the core's words.
// "collections-sent-prover": Midnight Relay's claim was sent and isn't on chain yet (its Claim
// follows it). "add-error-prover": an add went wrong and the form is closed.
// "claim-refused-prover": a claim refusal above a list that could not be loaded.
var COLLECTION_NO_PROVER_MODES = ["add-form-prover", "add-resume-prover", "collections-prover",
    "collections-sent-prover", "add-error-prover", "claim-refused-prover"]
// The claim of "collections-sent-prover" that was sent and isn't seen on chain yet.
var STUB_SENT_CLAIM_JOB = "col-claim-sent"
// The core's words (jobs.rs) when it refuses a collection step for want of the proving tools.
var STUB_CREATE_PROVER = "Logos Pioneers' proving tools aren't installed, so the collection can't be added. Nothing was paid or sent. Install them, then press Add collection in Logos Pioneers → Collections."
var STUB_RESUME_PROVER = "Logos Pioneers' proving tools aren't installed, so the collection can't be added. Nothing was paid or sent. Install them, then press Resume in Logos Pioneers → Collections."
var STUB_RESUME_PROVER_PAID = "Logos Pioneers' proving tools aren't installed, so the collection can't be finished. Install them, then press Resume in Logos Pioneers → Collections: what was paid is kept, so nothing is paid twice."
var STUB_CLAIM_PROVER = "Logos Pioneers' proving tools aren't installed, so the copy can't be claimed. Nothing was sent. Install them, then press Claim in Logos Pioneers → Collections."
// The core's words for the 0.7.2 states (the same sentences as jobs.rs and finisher.rs).
var STUB_HOLDING_STOPPED = "The network didn't answer while opening your NFT holding. Nothing was paid for it. Try again."
var STUB_ROOT_FORM = "This run record names its copy of the game in a form the referee doesn't take, so it can't be claimed. Nothing was paid. Update LNS Browser, finish the game again and claim from the finish screen."
var STUB_GAMES_UNREACHABLE = "Could not reach the referee's list of games. Check your connection and try again."
var STUB_REFEREE_UNREACHABLE = "The referee couldn't be reached to take your claim back. Press Try again in a few minutes: your run record and NFT holding are already paid for, so nothing is paid again."
var STUB_ALREADY_HELD = "You already claimed this game's Finisher NFT (#2)."
// A second game for the "finisher-unreachable" claims list.
var STUB_GAME_ID_2 = "00112233445566778899aabbccddeeff"

// A core `answer` object (strings except ok).
function stubAnswer(ok, state, message, replayCid, number) {
    return { ok: ok, state: state, message: message, replay_cid: replayCid || "", number: number ? String(number) : "" }
}

// The params LNS Browser sends for `lez.game.finish` in a Finisher stub mode (the app fires a
// fake intent with them). "finisher-too-long": a run record over 65,536 characters;
// "finisher-root-refused": a run record naming its game copy as cid://… (refused before paying).
export function stubFinisherParams(mode) {
    if (COMPLETION_MODES.indexOf(String(mode)) >= 0) {
        var santa = {
            format: "lns-game-replay/1", game_id: STUB_SANTA_GAME_ID,
            game_sha256: "cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34cd34",
            root: STUB_SANTA_ROOT, name: "santarun", look: 2, engine: "lns-sim/1", browser: "0.6.4",
            rate: 60, start: "hub", steps: 30735,
            // 514: Continue in this level (only the run with Continue has it).
            runs: String(mode) === "completion-continue" ? [[2, 40], [514, 1], [6, 12], [0, 3]] : [[2, 40], [6, 12], [0, 3]],
            end: { status: "WON", key: "great-christmas-tree", score: 9970, coins: 97, lives: 9, hash: "d6a9" }
        }
        return { version: "1", game_root: "cid://" + STUB_SANTA_ROOT, game_id: STUB_SANTA_GAME_ID,
            name: "santarun", title: "Santa Run", replay: JSON.stringify(santa) }
    }
    var run = {
        format: "lns-game-replay/1",
        game_id: STUB_GAME_ID,
        game_sha256: "ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12",
        root: STUB_GAME_ROOT,
        name: "gauntletrun",
        look: 3,
        engine: "lns-sim/1",
        browser: "0.6.4",
        rate: 60,
        start: "hub",
        steps: 15234,
        runs: [[2, 40], [6, 12], [0, 3]],
        end: { status: "WON", key: "goal", score: 1120, coins: 87, lives: 4, hash: "9f2c" }
    }
    if (String(mode) === "finisher-root-refused") run.root = "cid://" + STUB_GAME_ROOT
    if (String(mode) === "finisher-too-long") {
        var pad = []
        for (var i = 0; i < 12000; i++) pad.push([2, 1 + (i % 9)])
        run.runs = pad
    }
    return {
        version: "1",
        game_root: "cid://" + STUB_GAME_ROOT,
        game_id: STUB_GAME_ID,
        name: "gauntletrun",
        title: "Gauntlet Run",
        replay: JSON.stringify(run)
    }
}
var STUB_LIST_COUNT = 104

var STUB_LNS_NAMES = {}
STUB_LNS_NAMES[STUB_OTHER_1] = { name: "alice", display: "alice" }
STUB_LNS_NAMES[STUB_OTHER_3] = { name: "bob", display: "bob" }
STUB_LNS_NAMES[STUB_NAMES_PUB] = { name: "pioneer", display: "pioneer" }

var STUB_LNS_HELD = {
    alice: true,
    pioneer: true,
    satoshi: true
}

// Committed ChunkTech v2 zstd art fixtures (miniapp/test/fixtures/v2-zstd-manifest.json
// and v2-zstd-piece-0.json) for the Logos Pioneers CID so every stub state renders the picture.
var STUB_ART_TXS = {}
STUB_ART_TXS["3e65d85f63b7e25852ebd2be318d4329b2ba9e6bc73b5fa1a66510bcc6b035da"] = [
    [
        "AAEAAAAQef87XqYSxquTeacNTPaKrOA0YdJwPIExR1nM2hAlDukfexemrORb/9QnYMB4jLsw5X54OvtOV7oB7zgcqQAyAQEAAAAQef87XqYSxquT",
        "eacNTPaKrOA0YdJwPIExR1nM2hAlDgAAAAAAAAAAEHn/O16mEsark3mnDUz2iqzgNGHScDyBMUdZzNoQJQ7pH3sXpqzkW//UJ2DAeIy7MOV+eDr7",
        "Tle6Ae84HKkAMq0AAAABAiIvKj2VfyI9U7bOOXObWYznxyLx1k8NbW7jn8Ymnyw8JYMAAAAAAAAAAAcAAQAAAC4NtUFJUjq3XkzT9V0KX8hCDmk0",
        "xeaiUMhW73fGtbg2HQAAAGxvZ29zLXBpb25lZXJzLXVucmV2ZWFsZWQucG5nCQAAAGltYWdlL3BuZwEAAABSlDUnFMe1y61W+04spG04o6v8R9eg",
        "BfuEYhn0cGmasAHgkAAAAAAAAAEAAAAQef87XqYSxquTeacNTPaKrOA0YdJwPIExR1nM2hAlDhwBAAAAAAAAAAAAAAAAAAABEHn/O16mEsark3mn",
        "DUz2iqzgNGHScDyBMUdZzNoQJQ4wdQAAAAAAAAAAAAAAAAAAAPR+AAAAAAAAAAAAAAAAAAAAAAABAAAAYAAAAOHwzdtkMcU0jNoA5qLVV+9JTRuy",
        "47DOPXoJep0/wxvVY0Xsy79k//lBtSzGEoPyJ1EJ2+97V3C0+haLT6jHXTtJy1IdFBtCfhUfb3aupRxRq0dz07PUtwyjo+vaWKmdLwAec7UNO+m6",
        "xuEEBJ8KjTeDLE0fadD8DlI0rl82pDRgjA=="
    ].join(""),
    19973
]
STUB_ART_TXS["5294352714c7b5cbad56fb4e2ca46d38a3abfc47d7a005fb846219f470699ab0"] = [
    [
        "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"
    ].join(""),
    19972
]

var STUB_ROOM_STATE_PDA = Verify.b58encode(Codec.roomStatePda(STUB_ROOM))

function envOk(val) {
    return JSON.stringify({ success: true, value: val, error: null })
}

function envErr(msg) {
    return JSON.stringify({ success: false, value: null, error: msg })
}

function actorStateAccount(programId, bytes) {
    var map = {}
    map[programId] = bytes
    return { data: { actor_states: map } }
}

function encodeStubRoomState(total, cap, firstLine) {
    return [2].concat(
        Verify.u64le(total),
        Verify.u64le(cap),
        Verify.u64le(firstLine),
        Verify.b58decode32(STUB_GATE),
        Verify.unhex(STUB_GATE_IMAGE_ID),
        Verify.b58decode32(STUB_NFT),
        Verify.b58decode32(STUB_COL),
        Verify.unhex(STUB_SUBMISSION_ID),
        Verify.unhex(STUB_ZONE_ID)
    )
}

function encodeStubEntryRecord(entry) {
    var msgBytes = Verify.utf8(entry.message || "")
    var userBytes = Verify.utf8(entry.username || "")
    return [2].concat(
        Verify.u64le(entry.number),
        Verify.b58decode32(entry.actor),
        Verify.unhex(entry.slot),
        Verify.u64le(entry.blockTimeMs),
        Verify.u64le(entry.blockId || 20412),
        Codec.u32le(msgBytes.length),
        msgBytes,
        Codec.u32le(userBytes.length),
        userBytes
    )
}

function encodeStubUsernameMarker(number, actor) {
    return [1].concat(
        Verify.u64le(number),
        Verify.b58decode32(actor)
    )
}

function decodeStubRoomAct(instructionHex) {
    try {
        var bytes = Verify.unhex(String(instructionHex || ""))
        if (bytes.length < 41 || bytes[0] !== 0) {
            return { slot: STUB_SLOT, message: "Hello from Logos Pioneers!", username: "" }
        }
        var slot = Verify.hex(bytes.slice(1, 33))
        var msgLen = Codec.readU32le(bytes, 33)
        var msg = Codec.decodeUtf8(bytes, 37, msgLen)
        var userOff = 37 + msgLen
        var userLen = Codec.readU32le(bytes, userOff)
        var username = Codec.decodeUtf8(bytes, userOff + 4, userLen)
        return { slot: slot, message: msg, username: username }
    } catch (e) {
        return { slot: STUB_SLOT, message: "Hello from Logos Pioneers!", username: "" }
    }
}

function validateStubUsernameLabel(raw) {
    var norm = String(raw || "").trim().toLowerCase()
    if (norm === "") return { ok: false, normalized: "", error: "Username must be 1 to 32 characters." }
    if (norm.length > Codec.MAX_USERNAME_BYTES) return { ok: false, normalized: norm, error: "Username must be 1 to 32 characters." }
    if (!/^[a-z0-9-]+$/.test(norm)) return { ok: false, normalized: norm, error: "Use only lowercase letters (a-z), numbers (0-9), and hyphens (-)." }
    if (norm.charAt(0) === "-" || norm.charAt(norm.length - 1) === "-") return { ok: false, normalized: norm, error: "Username cannot start or end with a hyphen." }
    if (norm.indexOf("--") >= 0) return { ok: false, normalized: norm, error: "Username cannot contain two hyphens in a row (--)." }
    return { ok: true, normalized: norm, error: "" }
}

function initialRoomEntries(mode) {
    if (mode === "not_deployed") return []
    if (mode === "claim_done") {
        return [
            {
                number: 1,
                actor: STUB_OTHER_1,
                slot: STUB_SLOT_2,
                message: "First Pioneer checking in from testnet.",
                blockTimeMs: 1797449400000,
                blockId: 20412
            },
            {
                number: 2,
                actor: STUB_OTHER_3,
                slot: STUB_SLOT_3,
                message: "",
                blockTimeMs: 1797450000000,
                blockId: 20419
            },
            {
                number: 3,
                actor: STUB_OTHER_2,
                slot: STUB_SLOT_4,
                message: "Private claim, private proof, public hello.",
                blockTimeMs: 1797450600000,
                blockId: 20425
            },
            {
                number: 11,
                actor: STUB_OTHER_4,
                slot: STUB_SLOT_4,
                message: "Eleven Pioneers in so far.",
                blockTimeMs: 1797451200000,
                blockId: 20431
            }
        ]
    }
    if (mode === "entered_pioneer_name") {
        return [
            {
                number: 1,
                actor: STUB_OTHER_1,
                slot: STUB_SLOT_2,
                message: "First Pioneer checking in from testnet.",
                blockTimeMs: 1797449400000,
                blockId: 20412
            },
            {
                number: 2,
                actor: STUB_OTHER_3,
                slot: STUB_SLOT_3,
                message: "",
                blockTimeMs: 1797450000000,
                blockId: 20419
            },
            {
                number: 11,
                actor: STUB_OTHER_2,
                slot: STUB_SLOT_4,
                message: "Just ahead of #12.",
                blockTimeMs: 1797450600000,
                blockId: 20430
            },
            {
                number: 12,
                actor: STUB_PUB,
                slot: STUB_SLOT,
                message: "Pioneer #12 checking in.",
                blockTimeMs: 1797451200000,
                blockId: 20442
            }
        ]
    }
    if (mode === "entered" || mode === "entered_copied" || mode === "tools-outdated") {
        return [
            {
                number: 1,
                actor: STUB_PUB,
                slot: STUB_SLOT,
                message: "First in the Logos Pioneers room.",
                blockTimeMs: 1797449400000,
                blockId: 20412
            },
            {
                number: 2,
                actor: STUB_OTHER_1,
                slot: STUB_SLOT_2,
                message: "Glad to be here on LEZ testnet.",
                blockTimeMs: 1797450000000,
                blockId: 20418
            },
            {
                number: 3,
                actor: STUB_OTHER_3,
                slot: STUB_SLOT_3,
                message: "",
                blockTimeMs: 1797450600000,
                blockId: 20424
            },
            {
                number: 4,
                actor: STUB_OTHER_2,
                slot: STUB_SLOT_4,
                message: "",
                blockTimeMs: 1797451200000,
                blockId: 20430
            }
        ]
    }
    if (mode === "first_line_done") {
        return [
            {
                number: 1,
                actor: STUB_OTHER_1,
                slot: STUB_SLOT_2,
                message: "First Pioneer checking in from testnet.",
                blockTimeMs: 1797449400000,
                blockId: 20412
            },
            {
                number: 2,
                actor: STUB_OTHER_3,
                slot: STUB_SLOT_3,
                message: "",
                blockTimeMs: 1797450000000,
                blockId: 20419
            },
            {
                number: 3,
                actor: STUB_OTHER_2,
                slot: STUB_SLOT_4,
                message: "Private claim, private proof, public hello.",
                blockTimeMs: 1797450600000,
                blockId: 20425
            },
            {
                number: 4,
                actor: STUB_OTHER_4,
                slot: STUB_SLOT_4,
                message: "",
                blockTimeMs: 1797451200000,
                blockId: 20431
            },
            {
                number: 111,
                actor: STUB_OTHER_1,
                slot: STUB_SLOT_2,
                message: "Last seat in the first 111.",
                blockTimeMs: 1797510000000,
                blockId: 21111
            },
            {
                number: 112,
                actor: STUB_PUB,
                slot: STUB_SLOT,
                message: "Pioneer #112 reporting in.",
                blockTimeMs: 1797510600000,
                blockId: 21118
            }
        ]
    }
    if (mode === "room_full") {
        return [
            {
                number: 1,
                actor: STUB_OTHER_1,
                slot: STUB_SLOT_2,
                message: "First Pioneer checking in from testnet.",
                blockTimeMs: 1797449400000,
                blockId: 20412
            },
            {
                number: 2,
                actor: STUB_OTHER_3,
                slot: STUB_SLOT_3,
                message: "",
                blockTimeMs: 1797450000000,
                blockId: 20419
            },
            {
                number: 3,
                actor: STUB_OTHER_2,
                slot: STUB_SLOT_4,
                message: "Private claim, private proof, public hello.",
                blockTimeMs: 1797450600000,
                blockId: 20425
            },
            {
                number: 4,
                actor: STUB_OTHER_4,
                slot: STUB_SLOT_4,
                message: "",
                blockTimeMs: 1797451200000,
                blockId: 20431
            },
            {
                number: 111,
                actor: STUB_OTHER_1,
                slot: STUB_SLOT_2,
                message: "Closing out the first 111.",
                blockTimeMs: 1797510000000,
                blockId: 21111
            },
            {
                number: 112,
                actor: STUB_OTHER_2,
                slot: STUB_SLOT_3,
                message: "First past the line.",
                blockTimeMs: 1797510600000,
                blockId: 21118
            },
            {
                number: 1111,
                actor: STUB_OTHER_3,
                slot: STUB_SLOT_4,
                message: "Final entry — room capped at 1,111.",
                blockTimeMs: 1797600000000,
                blockId: 22999
            }
        ]
    }
    return [
        {
            number: 1,
            actor: STUB_OTHER_1,
            slot: STUB_SLOT_2,
            message: "First Pioneer checking in from testnet.",
            blockTimeMs: 1797449400000,
            blockId: 20412
        },
        {
            number: 2,
            actor: STUB_OTHER_3,
            slot: STUB_SLOT_3,
            message: "",
            blockTimeMs: 1797450000000,
            blockId: 20419
        },
        {
            number: 3,
            actor: STUB_OTHER_2,
            slot: STUB_SLOT_4,
            message: "Private claim, private proof, public hello.",
            blockTimeMs: 1797450600000,
            blockId: 20425
        },
        {
            number: 4,
            actor: STUB_OTHER_4,
            slot: STUB_SLOT_4,
            message: "",
            blockTimeMs: 1797451200000,
            blockId: 20431
        }
    ]
}

function stubReverseReply(account) {
    var s = String(account || "").trim()
    if (s.indexOf("Private/") === 0) {
        return envErr("a private account has no public name; the wallet doesn't ask the network about it")
    }
    var bare = s.indexOf("Public/") === 0 ? s.slice(7) : s
    var hit = STUB_LNS_NAMES[bare] || null
    return envOk(hit)
}

// ── Proof requests from other apps (0.9, LP-0001 T4) ──
// "sheet-*": another app ("my_club_ui") asked for a membership proof; the sheet in each state.
// "topup-*": Get a top-up on the wallet card, with each faucet answer ("topup-arrived": sent, and
// the public balance goes up at the next status read).
// "sheet-ask-backend": asked through the app's backend module, for a 2-hour pass (a 6-hour one).
// "sheet-ask-oldcore": a request as a core before 0.7.0 words it (the app's own lists show).
// "sheet-unfollowed": the core no longer has the request once approved (the app shows it).
export var SHEET_MODES = ["sheet-ask", "sheet-ask-short", "sheet-ask-prover", "sheet-ask-nonft", "sheet-ask-other",
    "sheet-ask-backend", "sheet-ask-oldcore",
    "sheet-two", "sheet-refused", "sheet-proving", "sheet-shield", "sheet-block", "sheet-done", "sheet-back",
    "sheet-failed", "sheet-declined", "sheet-expired", "sheet-cancelled", "sheet-unfollowed",
    "sheet-topup-sent", "sheet-topup-refused"]
export var TOPUP_MODES = ["topup-sent", "topup-arrived", "topup-too-soon", "topup-window", "topup-not-pioneer", "topup-daily",
    "topup-paused", "topup-busy", "topup-held", "topup-other"]
// Short of LEZ for a proof: 2,050,000 public and 4,900,000 private, as after a full run.
var SHEET_SHORT_MODES = ["sheet-ask-short", "sheet-topup-sent", "sheet-topup-refused"]
var STUB_SHEET_APP = "my_club_ui"
var STUB_SHEET_PURPOSE = "Open the members' lounge"
var STUB_SHEET_OTHER_COL = "5r9XoMmrjQzpZXzWQN7bD9oRYhK1yEuUp4mKHgx5rhwm"

export function isSheetStubMode(mode) {
    return SHEET_MODES.indexOf(String(mode || "")) >= 0 || TOPUP_MODES.indexOf(String(mode || "")) >= 0
}

/// What the app presses after it opens in `mode`, as a person would: {approve, decline, back,
/// topup, wallet} (wallet: scroll to the wallet card).
export function sheetStubScript(mode) {
    var m = String(mode || "")
    var approve = ["sheet-refused", "sheet-proving", "sheet-shield", "sheet-block", "sheet-done", "sheet-back",
        "sheet-failed", "sheet-unfollowed"].indexOf(m) >= 0
    return {
        approve: approve,
        decline: m === "sheet-declined",
        back: m === "sheet-back",
        topup: m === "sheet-topup-sent" || m === "sheet-topup-refused" || TOPUP_MODES.indexOf(m) >= 0,
        wallet: TOPUP_MODES.indexOf(m) >= 0
    }
}

// A pending request as core 0.6.2 worded it (the app never shows these words).
function stubOldSheetRequest(id, app, collection, created, expires) {
    return {
        id: id, app: app, kind: "membership_proof", state: "pending", created: created, expires: expires,
        summary: STUB_SHEET_PURPOSE,
        sheet: {
            title: "Prove you hold a Logos Pioneers NFT", app: app, mode: "offchain", program: STUB_NFT,
            collection: collection, purpose: STUB_SHEET_PURPOSE, username: "",
            what_becomes_public: ["A pass showing you hold an NFT of collection " + collection],
            what_stays_private: ["Which Logos Pioneers NFT you hold"],
            proving_note: ""
        }
    }
}

var STUB_CHAIN_SEES = ["A pass at this NFT's pass number: a code bound to this app's request, and until when it is good",
    "A private transaction that pays the fee",
    "If the private account needs fee money: a move of test LEZ from your public account to your private account"]
// The display names in the stub apps' package manifests (core 0.7.0 reads them).
var STUB_DISPLAY_NAMES = { my_club_ui: "My Club" }

/// A pending request as core 0.7.0 gives it (sdk.rs request_membership_proof): `caller` is the
/// module name Basecamp reported (it may end in _backend), `ttl` the asked length in ms.
function stubSheetRequest(id, app, collection, created, expires, caller, ttl) {
    var q = stubOldSheetRequest(id, app, collection, created, expires)
    var t = ttl || 3600000
    var len = t <= 3600000 ? 3600000 : (t <= 21600000 ? 21600000 : 86400000)
    var sh = q.sheet
    var shown = STUB_DISPLAY_NAMES[app] ? STUB_DISPLAY_NAMES[app] + " (" + app + ")" : app
    sh.title = shown + " asks you to prove you hold a Logos Pioneers NFT"
    if (STUB_DISPLAY_NAMES[app]) sh.display_name = STUB_DISPLAY_NAMES[app]
    sh.caller = caller || app
    sh.collection_name = "Logos Pioneers"
    sh.ttl = t
    sh.pass_ms = len
    sh.pass_quant_ms = 600000
    sh.pass_skew_ms = 30000
    sh.what_becomes_public = STUB_CHAIN_SEES
    sh.this_app_learns = ["That this wallet holds a Logos Pioneers NFT",
        "Until when the pass is good: up to " + (len === 3600000 ? "1 hour" : (len === 21600000 ? "6 hours" : "24 hours"))
            + " from when you approve (a pass starts at the last whole 10 minutes)",
        "A pass number that stays the same each time this NFT is proven, for any app"]
    sh.chain_sees = STUB_CHAIN_SEES
    sh.nobody_learns = ["Which Logos Pioneers NFT you hold", "Which private account holds it", "Your balances"]
    sh.cost = "About 5.4M test LEZ in fees (at most 9.5M). The wallet needs 9.5M on hand to start."
    sh.cost_likely = "5400000"
    sh.cost_at_most = "9500000"
    sh.cost_on_hand = "9500000"
    sh.time = "About 8 minutes of proving on this computer, using about 7.5 GB of memory."
    sh.note = "A new proof replaces this NFT's earlier pass, also one made for the room."
    return q
}

// A game claim quote's `costs` as core 0.7.0 gives them (jobs.rs): the caps the account must
// hold, and what the claim likely pays at base fees of 8 (finisher.rs likely_costs), or null
// likely fields when the fees couldn't be read.
function stubQuoteCosts(storage, holding, replayBytes, feesKnown) {
    var total = storage + holding
    var out = { storage: String(storage), holding: String(holding), total: String(total), at_most: String(total),
        likely_storage: null, likely_holding: null, likely_total: null, base_fee_exec: null, base_fee_stor: null }
    if (!feesKnown) return out
    var piece = Math.max(1, Math.ceil(replayBytes / 6))
    var kib = Math.ceil(piece / 1024)
    var ls = (5050 + 1562 * kib + 8211) * 8 + (piece + 45 + 440 + 407 + 440) * 8
    var lh = holding > 0 ? 41488 * 8 + (33 + 751) * 8 : 0
    out.likely_storage = String(ls)
    out.likely_holding = String(lh)
    out.likely_total = String(ls + lh)
    out.base_fee_exec = 8
    out.base_fee_stor = 8
    return out
}

// topup("request") as core 0.7.0 answers it (lib.rs topup, faucet.rs topup_words).
function stubTopupReply(mode) {
    var m = String(mode || "")
    function no(code, words, after) {
        var out = { ok: false, code: code, words: words }
        if (after) out.retry_after = after
        return JSON.stringify(out)
    }
    if (m === "topup-sent" || m === "topup-arrived" || m === "sheet-topup-sent") return JSON.stringify({ ok: true, code: "SENT", words: "Sent 20M test LEZ. It arrives in a few minutes.", account: STUB_PUB, amount: "20000000", tx: STUB_TX, next_topup_ms: Date.now() + 86400000 })
    if (m === "topup-too-soon" || m === "sheet-topup-refused") return no("TOO_SOON", "This wallet had a top-up recently. Try again later.", "2026-12-27 14:05 UTC")
    if (m === "topup-window") return no("WINDOW_LIMIT", "This wallet has had all its top-ups for now. Try again later.", "2027-01-12 09:00 UTC")
    if (m === "topup-not-pioneer") return no("NOT_A_PIONEER", "Top-ups are for wallets that had the Logos Pioneers grant. Get the grant first.")
    if (m === "topup-daily") return no("DAILY_LIMIT", "Today's top-ups are all given out. Try again tomorrow.")
    if (m === "topup-paused") return no("PAUSED", "Top-ups are paused for now. Try again later.")
    if (m === "topup-busy") return no("BUSY", "The faucet is busy. Try again in a minute.")
    if (m === "topup-held") return no("SEND_HELD", "The faucet couldn't tell whether the top-up went out. Check the balance in an hour before asking again.")
    return no("SEND_FAILED", "The top-up couldn't be sent. Try again shortly.")
}

// topup("info") as core 0.7.0 passes on the faucet's GET /topup (its numbers as text).
function stubTopupInfo(mode) {
    var m = String(mode || "")
    return JSON.stringify({ ok: true, amount: "20000000", min_hours_between: "24", per_window: "3", window_days: "30",
        per_day: "500", paused: m === "topup-paused", left_today: m === "topup-daily" ? "0" : "412" })
}

/**
 * Creates a fake Basecamp `logos` bridge (`callModuleAsync` + `callModule` + `request`)
 * implementing both `logos_pioneers_core` and (optionally) `names` for plain `qml` previews
 * and automated JS tests.
 */
// ── Portraits (0.8.0): answered from stub_portraits.mjs, which the core itself wrote ──

var STUB_PORTRAITS_FOLDER = "/home/example/.local/share/Basecamp/module_data/logos_pioneers_core/default/portraits/5e0d6a91c3b27f48"

function stubSeedProblem(seed) {
    var t = String(seed || "").replace(/^\s+|\s+$/g, "")
    if (t === "") return "Enter a seed, or press Shuffle for a new one."
    if (t.length > 32) return "A seed is at most 32 characters."
    if (!/^[A-Za-z0-9 ._-]+$/.test(t)) return "A seed can use letters, digits, spaces, dashes, dots and underscores only."
    return ""
}

// The portrait with draw number `draw` in the fixture, or null.
function stubPortraitByDraw(draw) {
    for (var i = 0; i < STUB_PORTRAITS.length; i++) if (STUB_PORTRAITS[i].draw === Number(draw)) return STUB_PORTRAITS[i]
    return null
}

// A saved portrait file's preview as prepare_picture gives it: the 24×24 pixels 5× (120 px).
function stubPortraitPreview(portrait) {
    var src = Verify.b64decode(portrait.rgba_b64)
    var side = 120
    var out = new Uint8Array(side * side * 4)
    for (var y = 0; y < side; y++) {
        for (var x = 0; x < side; x++) {
            var g = (Math.floor(y / 5) * 24 + Math.floor(x / 5)) * 4
            var o = (y * side + x) * 4
            out[o] = src[g]; out[o + 1] = src[g + 1]; out[o + 2] = src[g + 2]; out[o + 3] = src[g + 3]
        }
    }
    return { width: side, height: side, rgba_b64: b64encode(out) }
}

// "claim-refused-prover" (0.8.0): the collection whose claim the banner above the list refused
// (the list itself could not be loaded).
export function stubRefusedClaimItem() {
    return { config: STUB_COL_CFG_2, definition: STUB_COL_DEF_2, name: "Midnight Relay" }
}

export function createStubBridge(mode) {
    var m = String(mode || "empty")
    var entries = initialRoomEntries(m)
    var isToolsOutdated = m === "tools-outdated"
    var isColNotEntered = m === "collections-not-entered"
    var isColEntered = m === "collections-empty" || m === "collections-list-3" || m === "claiming"
        || m === "collections-claimed" || m === "add-form" || m === "add-pending" || m === "add-resume"
        || m === "add-done" || m === "faucet-refused" || m === "add-form-multi"
        || m === "collections-claimed-percopy"
    // 0.8.0: the same screens without the proving tools.
    var isColNoProver = COLLECTION_NO_PROVER_MODES.indexOf(m) >= 0
    if (isColNoProver) isColEntered = true
    // Portraits (0.8.0): a Pioneer who entered the room, with one picture per copy offered.
    var isPortraits = m === "portraits-empty" || m === "portraits-grid" || m === "portraits-big" || m === "portraits-handoff"
    if (isPortraits) isColEntered = true
    // add-adopted: the screen was reopened while a create still runs in the core (0.7.1).
    var isAddAdopted = m === "add-adopted"
    if (isAddAdopted) isColEntered = true
    // The views (0.8.1): a Pioneer who entered the room and holds four copies.
    var isView = VIEW_MODES.indexOf(m) >= 0
    if (isView) isColEntered = true
    var isAnim = ANIM_VIEW_MODES.indexOf(m) >= 0
    var perCopyMode = m === "add-form-multi" || m === "collections-claimed-percopy" || isPortraits || isView
    // Finisher modes: a person who never entered the room finished a game in LNS Browser.
    var isFinisher = FINISHER_MODES.indexOf(m) >= 0
    var isCompletion = COMPLETION_MODES.indexOf(m) >= 0
    var isClaimRunning = m === "claim_running_shield" || m === "claim_running_prove"
    var isClaimedLike = m === "claimed" || m === "claim_done" || m === "room_closed_share" || m === "room_full" || isColNotEntered
    var isEnteredLike = m === "entered" || m === "entered_pioneer_name" || m === "first_line_done" || m === "entered_copied" || isToolsOutdated || isColEntered
    var initialTotal = m === "room_full" ? Codec.DEFAULT_ROOM_CAP : (m === "first_line_done" ? 112 : (m === "entered_pioneer_name" ? 12 : (m === "claim_done" ? 11 : entries.length)))
    var initialCollections = (m === "collections-empty") ? [] : [
        {
            config: STUB_COL_CFG_1,
            definition: STUB_COL_DEF_1,
            master: STUB_COL_DEF_1,
            creator: STUB_PUB,
            name: "Pioneer Sketches",
            uri: STUB_ART_CID,
            copies: 25,
            supply: "26",
            minted: 4,
            sold_out: false,
            listed_at: "2026-12-20T10:00:00Z"
        },
        {
            config: STUB_COL_CFG_2,
            definition: STUB_COL_DEF_2,
            master: STUB_COL_DEF_2,
            creator: STUB_OTHER_1,
            name: "Midnight Relay",
            uri: STUB_ART_CID,
            copies: 10,
            supply: "11",
            minted: (m === "collections-claimed") ? 2 : 1,
            sold_out: false,
            listed_at: "2026-12-20T11:00:00Z"
        },
        {
            config: STUB_COL_CFG_3,
            definition: STUB_COL_DEF_3,
            master: STUB_COL_DEF_3,
            creator: STUB_OTHER_3,
            name: "First Line Badges",
            uri: STUB_ART_CID,
            copies: 3,
            supply: "4",
            minted: 3,
            sold_out: true,
            listed_at: "2026-12-20T12:00:00Z"
        }
    ]
    if (m === "add-done" || m === "collections-sent-prover") {
        initialCollections = initialCollections.concat([{
            config: STUB_COL_CFG_NEW,
            definition: STUB_COL_DEF_NEW,
            master: STUB_COL_DEF_NEW,
            creator: STUB_PUB,
            name: "Orbit Postcards",
            uri: STUB_ART_CID,
            copies: 12,
            supply: "13",
            minted: 0,
            sold_out: false,
            listed_at: "2026-12-20T13:00:00Z"
        }])
    }
    if (m === "collections-claimed-percopy") {
        initialCollections = initialCollections.concat([{
            config: STUB_COL_CFG_NEW,
            definition: STUB_COL_DEF_NEW,
            master: STUB_COL_DEF_NEW,
            creator: STUB_OTHER_1,
            name: "Pioneer Faces",
            uri: STUB_LIST_CID,
            copies: 104,
            supply: "105",
            minted: 3,
            sold_out: false,
            listed_at: "2026-12-22T09:00:00Z",
            records_copies: true
        }])
    }
    if (isFinisher) {
        initialCollections = [{
            config: STUB_FIN_CFG,
            definition: STUB_FIN_DEF,
            master: STUB_FIN_DEF,
            creator: STUB_REFEREE,
            name: "Gauntlet Run Finishers",
            uri: STUB_ART_CID,
            copies: 100000,
            supply: "100001",
            minted: m === "finisher-landed" ? 2 : 1,
            sold_out: false,
            listed_at: "",
            records_copies: true,
            mint_program: "7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx",
            minter: STUB_REFEREE,
            description: STUB_FIN_DESCRIPTION,
            finisher: { game_id: STUB_GAME_ID, name: "gauntletrun", title: "Gauntlet Run" }
        }].concat(initialCollections.slice(0, 2))
    }
    // Santa Run's two collections, as the referee lists them (the Completion screens and the views).
    var santaRowView = function(config, def, name, mint, description, completion, minted) {
        return { config: config, definition: def, master: def, creator: STUB_REFEREE, name: name,
            uri: isAnim && completion ? STUB_ANIM_URIS[0] : STUB_ART_CID, copies: 100000, supply: "100001", minted: minted, sold_out: false,
            listed_at: "", records_copies: true, mint_program: mint, minter: STUB_REFEREE,
            description: description,
            finisher: { game_id: STUB_SANTA_GAME_ID, name: "santarun", title: "Santa Run", completion: completion } }
    }
    if (isCompletion) {
        initialCollections = [
            santaRowView(STUB_SANTA_FIN_CFG, STUB_SANTA_FIN_DEF, "Santa Run Finishers", "7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx",
                STUB_SANTA_FIN_DESCRIPTION, false, 3),
            santaRowView(STUB_CMP_CFG, STUB_CMP_DEF, "Santa Run Completion", STUB_MINT_V4, STUB_CMP_DESCRIPTION, true, 1)
        ].concat(initialCollections.slice(1, 2))
    }
    if (isView) {
        initialCollections = [
            santaRowView(STUB_SANTA_FIN_CFG, STUB_SANTA_FIN_DEF, "Santa Run Finishers", "7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx",
                STUB_SANTA_FIN_DESCRIPTION, false, 3),
            santaRowView(STUB_CMP_CFG, STUB_CMP_DEF, "Santa Run Completion", STUB_MINT_V4, STUB_CMP_DESCRIPTION, true, 5),
            {
                config: STUB_COL_CFG_1, definition: STUB_COL_DEF_1, master: STUB_COL_DEF_1, creator: STUB_PUB,
                name: "Pioneer Sketches", uri: STUB_ART_CID, copies: 25, supply: "26", minted: 4, sold_out: false,
                listed_at: "2026-12-20T10:00:00Z", description: "Pencil sketches from the first week of the room."
            },
            {
                config: STUB_COL_CFG_NEW, definition: STUB_COL_DEF_NEW, master: STUB_COL_DEF_NEW, creator: STUB_OTHER_1,
                name: "Pioneer Faces", uri: STUB_LIST_CID, copies: 104, supply: "105", minted: 3, sold_out: false,
                listed_at: "2026-12-22T09:00:00Z", records_copies: true
            }
        ]
    }
    var isRows = ROWS_VIEW_MODES.indexOf(m) >= 0
    if (isRows) {
        var dartsRow = function(config, def, mint, minted, flags) {
            var fin = { game_id: STUB_DARTS_GAME_ID, name: "shelfdarts", title: "Parallel Shelf Darts" }
            var fk = Object.keys(flags)
            for (var f = 0; f < fk.length; f++) fin[fk[f]] = flags[fk[f]]
            return { config: config, definition: def, master: def, creator: STUB_REFEREE, name: "Parallel Shelf Darts",
                uri: STUB_ART_CID, copies: 100000, supply: "100001", minted: minted, sold_out: false, listed_at: "",
                records_copies: true, mint_program: mint, minter: STUB_REFEREE, description: STUB_DARTS_DESCRIPTION,
                finisher: fin }
        }
        initialCollections = [
            dartsRow(STUB_DARTS_CFG, STUB_DARTS_DEF, STUB_MINT_V4, 3, { noted: true }),
            dartsRow(STUB_DARTS_OLD_CFG, STUB_DARTS_OLD_DEF, "7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx", 3, { earlier: true })
        ].concat(initialCollections.slice(1, 3))
    }
    var initialCopies = []
    if (isRows) {
        initialCopies = [{
            config: STUB_DARTS_CFG, definition: STUB_DARTS_DEF, name: "Parallel Shelf Darts", uri: STUB_ART_CID,
            holding: STUB_DARTS_HOLD_1, copy_number: 1, tx: "", block: 31575, records_copies: true,
            completion: null, rows: stubDartsRows(501, 156, 9), verified_on_chain: true, unchecked: false
        }, {
            config: STUB_DARTS_OLD_CFG, definition: STUB_DARTS_OLD_DEF, name: "Parallel Shelf Darts", uri: STUB_ART_CID,
            holding: STUB_DARTS_OLD_HOLD, copy_number: 2, tx: "", block: 31552, records_copies: true,
            completion: null, verified_on_chain: true, unchecked: false
        }, {
            config: STUB_CMP_CFG, definition: STUB_CMP_DEF, name: "Santa Run Completion", uri: STUB_ART_CID,
            holding: STUB_VIEW_HOLD_CMP, copy_number: 4, tx: "", block: 48213, records_copies: true,
            completion: STUB_VIEW_NOTE, verified_on_chain: true, unchecked: false
        }, {
            config: STUB_COL_CFG_1, definition: STUB_COL_DEF_1, name: "Pioneer Sketches", uri: STUB_ART_CID,
            holding: STUB_HOLDING_1, copy_number: 1, tx: STUB_TX, block: 20440, records_copies: false,
            completion: null, verified_on_chain: true, unchecked: false
        }]
    } else if (isView) {
        initialCopies = [{
            config: STUB_CMP_CFG, definition: STUB_CMP_DEF, name: "Santa Run Completion", uri: STUB_ART_CID,
            holding: STUB_VIEW_HOLD_CMP, copy_number: 4, tx: "", block: 48213, records_copies: true,
            completion: isAnim ? STUB_ANIM_NOTE : STUB_VIEW_NOTE, verified_on_chain: true, unchecked: false
        }, {
            config: STUB_SANTA_FIN_CFG, definition: STUB_SANTA_FIN_DEF, name: "Santa Run Finishers", uri: STUB_ART_CID,
            holding: STUB_VIEW_HOLD_FIN, copy_number: 3, tx: "", block: 0, records_copies: true,
            completion: null, verified_on_chain: true, unchecked: false
        }, {
            config: STUB_COL_CFG_1, definition: STUB_COL_DEF_1, name: "Pioneer Sketches", uri: STUB_ART_CID,
            holding: STUB_HOLDING_1, copy_number: 1, tx: STUB_TX, block: 20440, records_copies: false,
            completion: null, verified_on_chain: m !== "copies-grid", unchecked: m === "copies-grid"
        }, {
            config: STUB_COL_CFG_NEW, definition: STUB_COL_DEF_NEW, name: "Pioneer Faces", uri: STUB_LIST_CID,
            holding: STUB_HOLDING_3, copy_number: 3, tx: STUB_TX, block: 20470, records_copies: true,
            completion: null, verified_on_chain: true, unchecked: false
        }]
    }
    if (m === "copy-view-random" || m === "copy-view-drawing" || m === "copies-random") {
        initialCopies = [
            stubRandomCopy(STUB_HOLDING_1, 7, 903, "drawn"),
            stubRandomCopy(STUB_VIEW_HOLD_CMP, 12, 41, "drawn"),
            stubRandomCopy(STUB_VIEW_HOLD_FIN, 13, 0, "drawn"),
            stubRandomCopy(STUB_HOLDING_3, 14, null, "drawing")
        ]
        initialCollections[2] = { config: STUB_COL_CFG_2, definition: STUB_COL_DEF_2, master: STUB_COL_DEF_2, creator: STUB_PUB,
            name: "Skulls", uri: STUB_ART_CID, copies: 1111, supply: "1112", minted: 14, sold_out: false,
            listed_at: "2027-01-01T10:00:00Z", description: "1,111 skulls, drawn at random." }
    }
    if (m === "completion-copy") {
        initialCopies = [{
            config: STUB_CMP_CFG, definition: STUB_CMP_DEF, name: "Santa Run Completion", uri: STUB_ART_CID,
            holding: STUB_CMP_HOLD, copy_number: 1, tx: "", block: 0, records_copies: true,
            completion: STUB_CMP_NOTE, verified_on_chain: true
        }, {
            config: STUB_SANTA_FIN_CFG, definition: STUB_SANTA_FIN_DEF, name: "Santa Run Finishers", uri: STUB_ART_CID,
            holding: STUB_FIN_HOLD, copy_number: 3, tx: "", block: 0, records_copies: true,
            completion: null, verified_on_chain: true
        }]
    }
    if (m === "finisher-landed" || m === "finisher-already") {
        initialCopies = [{
            config: STUB_FIN_CFG,
            definition: STUB_FIN_DEF,
            name: "Gauntlet Run Finishers",
            uri: STUB_ART_CID,
            holding: STUB_FIN_HOLD,
            copy_number: 2,
            tx: "",
            block: 0,
            records_copies: true,
            verified_on_chain: true
        }]
    }
    var finClaim = function(extra) {
        var c = {
            game_id: STUB_GAME_ID, title: "Gauntlet Run", name: "gauntletrun", config: STUB_FIN_CFG,
            definition: STUB_FIN_DEF, collection_name: "Gauntlet Run Finishers", uri: STUB_ART_CID,
            replay_cid: STUB_LIST_CID, holding: STUB_FIN_HOLD, holding_open: true, state: "", number: 0,
            code: "", message: "", can_retry: false, updated_ms: 1766570000000
        }
        var k = Object.keys(extra)
        for (var i = 0; i < k.length; i++) c[k[i]] = extra[k[i]]
        return c
    }
    var initialFinClaims = []
    if (isView) {
        initialFinClaims = [finClaim({ game_id: STUB_SANTA_GAME_ID, title: "Santa Run", name: "santarun",
            config: STUB_CMP_CFG, definition: STUB_CMP_DEF, collection_name: "Santa Run Completion",
            holding: STUB_VIEW_HOLD_CMP, replay_cid: STUB_VIEW_REPLAY, state: "landed", number: 4, completion: true,
            nft: "Completion", message: "Your Completion NFT #4 for Santa Run is in Logos Pioneers → Collections." })]
    } else if (m === "completion-copy") {
        initialFinClaims = [finClaim({ game_id: STUB_SANTA_GAME_ID, title: "Santa Run", name: "santarun",
            config: STUB_CMP_CFG, definition: STUB_CMP_DEF, collection_name: "Santa Run Completion",
            holding: STUB_CMP_HOLD, state: "landed", number: 1, completion: true, nft: "Completion",
            message: "Your Completion NFT #1 for Santa Run is in Logos Pioneers → Collections." })]
    } else if (m === "finisher-retry") {
        initialFinClaims = [finClaim({ code: "BUSY", can_retry: true,
            message: "The referee is busy. Press Try again in Logos Pioneers → Collections in a minute." })]
    } else if (m === "finisher-landed" || m === "finisher-already") {
        initialFinClaims = [finClaim({ state: "landed", number: 2,
            message: "Your Finisher NFT #2 for Gauntlet Run is in Logos Pioneers → Collections." })]
    } else if (m === "finisher-unreachable") {
        // Sending a lost claim again gave up (Try again), and another on its way whose last check
        // got no answer from the referee.
        initialFinClaims = [
            finClaim({ code: "", can_retry: true, message: STUB_REFEREE_UNREACHABLE,
                answer: stubAnswer(true, "working", STUB_REFEREE_UNREACHABLE, STUB_LIST_CID) }),
            finClaim({ game_id: STUB_GAME_ID_2, title: "Sky Run", name: "skyrun", state: "verified", number: 5,
                unreachable: true, message: "Verified. Your Finisher NFT #5 is on its way: see Logos Pioneers → Collections.",
                answer: stubAnswer(true, "verified", "Verified.", STUB_LIST_CID, 5) })
        ]
    }
    if (m === "collections-list-3" || m === "claiming" || m === "faucet-refused" || m === "add-form" || m === "add-pending" || m === "add-resume" || m === "add-done" || m === "add-form-multi" || m === "collections-claimed-percopy" || isColNoProver) {
        initialCopies = [{
            config: STUB_COL_CFG_1,
            definition: STUB_COL_DEF_1,
            name: "Pioneer Sketches",
            uri: STUB_ART_CID,
            holding: STUB_HOLDING_1,
            copy_number: 1,
            tx: STUB_TX,
            block: 20440,
            verified_on_chain: true
        }]
        if (m === "collections-claimed-percopy") {
            initialCopies.push({
                config: STUB_COL_CFG_NEW,
                definition: STUB_COL_DEF_NEW,
                name: "Pioneer Faces",
                uri: STUB_LIST_CID,
                holding: STUB_HOLDING_3,
                copy_number: 3,
                tx: STUB_TX,
                block: 20470,
                records_copies: true,
                verified_on_chain: true
            })
        }
    } else if (m === "collections-claimed") {
        initialCopies = [
            {
                config: STUB_COL_CFG_1,
                definition: STUB_COL_DEF_1,
                name: "Pioneer Sketches",
                uri: STUB_ART_CID,
                holding: STUB_HOLDING_1,
                copy_number: 1,
                tx: STUB_TX,
                block: 20440,
                verified_on_chain: true
            },
            {
                config: STUB_COL_CFG_2,
                definition: STUB_COL_DEF_2,
                name: "Midnight Relay",
                uri: STUB_ART_CID,
                holding: STUB_HOLDING_2,
                copy_number: 2,
                tx: STUB_TX,
                block: 20445,
                verified_on_chain: true
            }
        ]
    }
    var initialPendingCreate = (m === "add-pending" || m === "add-resume" || m === "add-resume-prover" || isAddAdopted) ? {
        name: "Orbit Postcards",
        copies: 12,
        picture_path: "/home/example/Pictures/orbit.png",
        pasted_cid: "",
        step: "upload",
        faucet_tx: STUB_TX,
        cid: null,
        uri: null,
        piece_txs: {},
        staging: null,
        salt: null,
        config: null,
        definition: null,
        master: null,
        init_tx: null
    } : null
    var state = {
        mode: m,
        namesInstalled: m === "names_wallet",
        deployed: m !== "not_deployed",
        syncing: m === "syncing",
        helperOutdated: isToolsOutdated,
        proverReady: m !== "prover_missing" && !isColNoProver && !isToolsOutdated,
        faucetUrl: "https://lez.itsremi.app/faucet/pioneers",
        faucetCustom: false,
        faucetClaimed: m === "funded" || isClaimRunning || isClaimedLike || isEnteredLike,
        pubBal: m === "finisher-sheet-short" ? "1200000" : (isFinisher ? "25000000" : ((m === "funded" || m === "names_wallet" || m === "claim_running_shield") ? "25000000" : ((m === "claim_running_prove" || isClaimedLike) ? "3500000" : (isEnteredLike ? "2050000" : "0")))),
        finClaims: initialFinClaims,
        privBal: m === "claim_running_prove" ? "16000000" : (isClaimedLike ? "9500000" : (isEnteredLike ? "4900000" : "0")),
        holdsNft: isClaimedLike || isEnteredLike,
        entered: isEnteredLike,
        postCopied: m === "entered_copied" ? [STUB_PUB] : [],
        entryNumber: (m === "entered" || m === "entered_copied" || isToolsOutdated || isColEntered) ? 1 : (m === "entered_pioneer_name" ? 12 : (m === "first_line_done" ? 112 : null)),
        roomCap: Codec.DEFAULT_ROOM_CAP,
        roomFirstLine: Codec.DEFAULT_FIRST_LINE,
        roomTotal: initialTotal,
        roomEntries: entries,
        collections: initialCollections,
        heldCopies: initialCopies,
        pendingCreate: initialPendingCreate,
        entryByPda: {},
        takenUsernames: {},
        usernameByPda: {},
        connected: m !== "empty",
        requests: {},
        jobs: {},
        // collections_state sent_claims (0.8.0).
        sentClaims: [],
        seq: 1
    }
    // The sheet modes (0.9): a Pioneer who claimed, with the proving tools, and the request(s).
    if (isSheetStubMode(m)) {
        var shortOfLez = SHEET_SHORT_MODES.indexOf(m) >= 0 || TOPUP_MODES.indexOf(m) >= 0
        state.faucetClaimed = true
        state.holdsNft = m !== "sheet-ask-nonft"
        state.proverReady = m !== "sheet-ask-prover"
        state.pubBal = m === "sheet-ask-nonft" ? "25000000" : (shortOfLez ? "2050000" : "3500000")
        state.privBal = m === "sheet-ask-nonft" ? "0" : (shortOfLez ? "4900000" : "9500000")
        // The fee move to the private account is on its way: the totals add "plus … on its way".
        state.pendingPriv = m === "sheet-shield" ? "4600000" : "0"
        var opened = Date.now()
        state.sheetPolls = 0
        var makeReq = m === "sheet-ask-oldcore" ? stubOldSheetRequest : stubSheetRequest
        state.sheetRequests = TOPUP_MODES.indexOf(m) >= 0 ? [] : [makeReq("req-club-1", STUB_SHEET_APP,
            m === "sheet-ask-other" ? STUB_SHEET_OTHER_COL : STUB_COL, opened - 75000,
            m === "sheet-expired" ? opened + 3000 : opened + 525000,
            m === "sheet-ask-backend" ? STUB_SHEET_APP + "_backend" : "", m === "sheet-ask-backend" ? 7200000 : 0)]
        if (m === "sheet-two") state.sheetRequests.push(stubSheetRequest("req-quiz-2", "pioneer_quiz_ui", STUB_COL, opened - 20000, opened + 580000))
    }
    if (m === "collections-sent-prover") {
        state.sentClaims = [{ config: STUB_COL_CFG_2, job_id: STUB_SENT_CLAIM_JOB }]
        state.jobs[STUB_SENT_CLAIM_JOB] = {
            ok: true,
            id: STUB_SENT_CLAIM_JOB,
            op: "collection_claim",
            state: "not_seen_yet",
            step: "claiming",
            words: "The app restarted after sending a transaction. Checking the chain before doing anything else.",
            tx: STUB_TX,
            block: null,
            result: { config: STUB_COL_CFG_2, definition: STUB_COL_DEF_2, name: "Midnight Relay", uri: STUB_ART_CID, holding: STUB_HOLDING_2 },
            error: null
        }
    }
    if (isAddAdopted) {
        state.jobs["collection_create-adopted"] = {
            ok: true,
            id: "collection_create-adopted",
            op: "collection_create",
            state: "running",
            step: "upload",
            words: "Storing picture 3 of 12…",
            result: null
        }
    }

    function indexEntry(ent) {
        var ep = Verify.b58encode(Codec.roomEntryPda(STUB_ROOM, ent.number))
        state.entryByPda[ep] = ent
        var u = String(ent.username || "").trim().toLowerCase()
        if (u !== "") {
            state.takenUsernames[u] = { number: ent.number, actor: ent.actor }
            var up = Verify.b58encode(Codec.roomUsernameMarkerPda(STUB_ROOM, u))
            state.usernameByPda[up] = { number: ent.number, actor: ent.actor }
        }
    }
    for (var ei = 0; ei < state.roomEntries.length; ei++) {
        indexEntry(state.roomEntries[ei])
    }

    function nextId(prefix) {
        state.seq += 1
        return prefix + "-" + state.seq
    }

    function findOwnEntry() {
        for (var i = 0; i < state.roomEntries.length; i++) {
            if (state.roomEntries[i].actor === STUB_PUB) return state.roomEntries[i]
        }
        return null
    }

    function handleRead(rpcMethod, paramsJson) {
        var params = []
        try { params = JSON.parse(String(paramsJson || "[]")) } catch (e) { params = [] }
        if (!Array.isArray(params)) params = []

        if (rpcMethod === "getTransaction") {
            var hash = String(params[0] || "").trim().toLowerCase()
            var txRes = STUB_ART_TXS[hash] || null
            return JSON.stringify({ ok: true, result: txRes })
        }

        if (rpcMethod === "getAccountView") {
            var req = params[0]
            if (state.deployed && req && req.program_account_id === STUB_ROOM) {
                if (req.account_id === STUB_ROOM_STATE_PDA) {
                    return JSON.stringify({
                        ok: true,
                        result: actorStateAccount(STUB_ROOM, encodeStubRoomState(state.roomTotal, state.roomCap, state.roomFirstLine))
                    })
                }
                var hit = state.entryByPda[req.account_id]
                if (hit) {
                    return JSON.stringify({
                        ok: true,
                        result: actorStateAccount(STUB_ROOM, encodeStubEntryRecord(hit))
                    })
                }
                var uHit = state.usernameByPda[req.account_id]
                if (uHit) {
                    return JSON.stringify({
                        ok: true,
                        result: actorStateAccount(STUB_ROOM, encodeStubUsernameMarker(uHit.number, uHit.actor))
                    })
                }
            }
            return JSON.stringify({ ok: true, result: null })
        }

        return JSON.stringify({ ok: true, result: null })
    }

    function handleCore(method, args) {
        var a = args || []
        if (method === "get_config") {
            return envOk({
                sequencer: "https://testnet.lez.logos.co",
                zone: {
                    id: "testnet04",
                    zone_id: STUB_ZONE_ID,
                    channel: STUB_CHANNEL,
                    home: true
                },
                module_version: "0.7.0",
                features: ["request_access_with", "sent_state", "private_call", "membership_proof", "reverse"],
                wallet_sdk: { name: "names-wallet", version: "1.1", app: "logos_pioneers" }
            })
        }
        if (method === "status") {
            var own = findOwnEntry()
            return JSON.stringify({
                ok: true,
                version: "0.7.0",
                wallet_dir: "/home/example/.config/logos-pioneers/wallet",
                wallet_ready: true,
                wallet_error: null,
                network: {
                    id: "testnet04",
                    label: "Logos LEZ testnet 0.4.1",
                    rpc: "https://testnet.lez.logos.co",
                    zone_id: STUB_ZONE_ID,
                    channel: STUB_CHANNEL,
                    deployed: state.deployed
                },
                programs: {
                    nft_program: STUB_NFT,
                    gate: STUB_GATE,
                    gate_image_id: STUB_GATE_IMAGE_ID,
                    mint_program: state.deployed ? STUB_MINT : "",
                    room_program: state.deployed ? STUB_ROOM : "",
                    room_state: state.deployed ? STUB_ROOM_STATE_PDA : "",
                    collection: state.deployed ? STUB_COL : "",
                    submission_id: STUB_SUBMISSION_ID,
                    art_cid: STUB_ART_CID
                },
                accounts: {
                    public: STUB_PUB,
                    public_initial_key: STUB_PUB_INIT_KEY,
                    private: STUB_PRIV
                },
                balances: {
                    public: state.pubBal,
                    private: state.privBal,
                    pending_private_native: state.pendingPriv || "0",
                    full_run_needed: "25000000"
                },
                holding: { holds_nft: state.holdsNft, checked: !state.syncing },
                sync: {
                    running: state.syncing,
                    elapsed_seconds: state.syncing ? 83 : 0,
                    known: !state.syncing,
                    fresh: !state.syncing,
                    synced_at_ms: state.syncing ? 0 : Date.now(),
                    wallet_busy: false,
                    error: null
                },
                syncing: state.syncing,
                synced_at_ms: state.syncing ? 0 : Date.now(),
                room: state.syncing ? null : {
                    initialized: state.deployed,
                    total: state.roomTotal,
                    cap: state.roomCap,
                    first_line: state.roomFirstLine,
                    full: state.roomTotal >= state.roomCap,
                    entered: state.entered,
                    entry_number: state.entryNumber,
                    entry_message: own ? own.message : "",
                    entry_username: own ? (own.username || "") : "",
                    entry_block_time_ms: own ? own.blockTimeMs : 0,
                    entry_block_id: own ? (own.blockId || 0) : 0
                },
                faucet_url: state.faucetUrl,
                faucet_default_url: "https://lez.itsremi.app/faucet/pioneers",
                faucet_custom: state.faucetCustom,
                post_copied: state.postCopied.slice(),
                faucet_claimed: state.faucetClaimed,
                faucet_claimed_amount: state.faucetClaimed ? "25000000" : "0",
                helper_outdated: state.helperOutdated,
                prover: {
                    ready: state.proverReady,
                    dev_mode: false,
                    helper_installed: state.proverReady || state.helperOutdated,
                    helper_outdated: state.helperOutdated,
                    helper_version: state.helperOutdated ? "pioneers-cli 0.1.0" : (state.proverReady ? "pioneers-cli 0.2.0" : null),
                    r0vm_installed: state.proverReady || state.helperOutdated,
                    install_configured: true,
                    message: state.helperOutdated
                        ? "The Logos Pioneers helper is out of date. Press Update proving tools."
                        : (state.proverReady
                            ? "Prover installed and ready."
                            : "The proving tools aren't installed yet. Install them once before claiming or proving.")
                },
                active_job: null,
                collection_job: state.jobs["collection_create-adopted"] && state.jobs["collection_create-adopted"].state === "running"
                    ? state.jobs["collection_create-adopted"] : null
            })
        }
        if (method === "granted_accounts") {
            return envOk({
                connected: state.connected,
                accounts: state.connected ? [
                    { account: "Public/" + STUB_PUB, account_kind: "public" },
                    { account: "Private/" + STUB_PRIV, account_kind: "private" }
                ] : []
            })
        }
        if (method === "request_access" || method === "request_access_with") {
            if (state.connected) {
                return envOk({ request: null, state: "approved", accounts: ["Public/" + STUB_PUB, "Private/" + STUB_PRIV] })
            }
            var rid = nextId("acc")
            state.requests[rid] = { request: rid, kind: "connect", state: "pending" }
            return envOk(state.requests[rid])
        }
        if (method === "account_balances") {
            return envOk([
                { account: "Public/" + STUB_PUB, account_kind: "public", balance: state.pubBal, updating: false, error: null },
                { account: "Private/" + STUB_PRIV, account_kind: "private", balance: state.privBal, updating: false, error: null }
            ])
        }
        if (method === "faucet") {
            state.faucetClaimed = true
            state.pubBal = "25000000"
            return JSON.stringify({ ok: true, account: STUB_PUB_INIT_KEY, amount: "25000000", tx: STUB_TX, message: "Sent 25,000,000 LEZ. It arrives in about a minute." })
        }
        if (method === "mark_post_copied") {
            var pa = String(a[0] || "").trim()
            if (pa === "") return JSON.stringify({ ok: false, error: "Not an account address." })
            if (state.postCopied.indexOf(pa) < 0) state.postCopied.push(pa)
            return JSON.stringify({ ok: true, account: pa, post_copied: true })
        }
        if (method === "set_faucet_url") {
            var u = String(a[0] || "").trim()
            state.faucetUrl = u || "https://lez.itsremi.app/faucet/pioneers"
            state.faucetCustom = u !== ""
            return JSON.stringify({ ok: true, faucet_url: state.faucetUrl, custom: state.faucetCustom })
        }
        if (method === "propose_private_call") {
            var cid = nextId("claim")
            state.requests[cid] = { request: cid, kind: "private_call", state: "pending", phase: "plan", summary: String(a[2] || "") }
            return envOk(state.requests[cid])
        }
        if (method === "request_membership_proof") {
            var pid = nextId("proof")
            state.requests[pid] = { request: pid, kind: "membership_proof", state: "pending", collection: STUB_COL, status: { state: "awaiting-approval" } }
            return envOk(state.requests[pid])
        }
        if (method === "propose_call") {
            var eid = nextId("enter")
            state.requests[eid] = {
                request: eid,
                kind: "call",
                state: "pending",
                program: String(a[0] || ""),
                instructionHex: String(a[2] || "")
            }
            return envOk(state.requests[eid])
        }
        // ── Proof requests from other apps (0.9) ──
        if (method === "pending_requests") {
            var waiting = (state.sheetRequests || []).filter(function(q) { return q.state === "pending" })
            state.sheetPolls = (state.sheetPolls || 0) + 1
            // The app withdraws its request after the second read.
            if (state.mode === "sheet-cancelled" && state.sheetPolls > 2) {
                for (var wi = 0; wi < waiting.length; wi++) waiting[wi].state = "cancelled"
                waiting = []
            }
            // This app's own room proof waits there too for a moment: never on the sheet.
            return envOk(waiting.concat([stubSheetRequest("req-own-room", "logos_pioneers", STUB_COL, Date.now() - 1000, Date.now() + 599000)]).map(function(q) {
                var own = q.app === "logos_pioneers"
                return { id: q.id, app: q.app, kind: q.kind, state: q.state, created: q.created, expires: q.expires,
                    summary: q.summary, sheet: own ? { mode: "onchain", collection: STUB_COL } : q.sheet }
            }))
        }
        if ((method === "approve_request" || method === "reject_request") && String(a[0] || "").indexOf("req-") === 0
            && String(a[0] || "") !== "req-own-room") {
            var sq = null
            for (var si = 0; si < (state.sheetRequests || []).length; si++) if (state.sheetRequests[si].id === String(a[0])) sq = state.sheetRequests[si]
            if (!sq) return envErr("No such request.")
            if (sq.state !== "pending") return envErr("Request is already '" + sq.state + "'.")
            if (method === "reject_request") {
                sq.state = "rejected"
                return envOk({ request: sq.id, kind: sq.kind, state: "rejected", status: { state: "rejected" } })
            }
            // Today's core refuses an off-chain proof for another app.
            if (state.mode === "sheet-refused") return envErr("Use an on-chain membership proof request for entering the Logos Pioneers room.")
            sq.state = "running"
            return envOk({ request: sq.id, kind: sq.kind, state: "running", collection: STUB_COL, status: { state: "checking" } })
        }
        if (method === "membership_proof_status" && String(a[0] || "").indexOf("req-") === 0) {
            var pm = state.mode
            // The core no longer has the request (0.7.0 lets this app read any app's).
            if (pm === "sheet-unfollowed") return envErr("No such membership proof request for this app.")
            var pst = { state: "proving", elapsed_seconds: 190 }
            if (pm === "sheet-shield") pst = { state: "waiting-for-block", sent: "shield" }
            // Core 0.7.0: sent, its helper still waiting for the block (the request still running).
            if (pm === "sheet-block") pst = { state: "waiting-for-block", sent: "proof", tx_hash: STUB_TX, plain_message: "The proof was sent. Waiting for it to reach a block." }
            var nb = Math.floor((Date.now() - 30000) / 600000) * 600000
            if (pm === "sheet-done" || pm === "sheet-back") pst = { state: "ready", proof: { gate: STUB_GATE, slot: STUB_SLOT, not_before: nb, expires_at: nb + 3600000, tx_hash: STUB_TX } }
            if (pm === "sheet-failed") pst = { state: "failed", code: "FEE_RESERVE", plain_message: "Not enough test LEZ yet: need 4600000 more in your private account (plus 5500000 move fee); short by 8050000. Claim test LEZ from the faucet first." }
            return envOk({ request: String(a[0] || ""), kind: "membership_proof", state: pst.state === "ready" ? "done" : (pst.state === "failed" ? "failed" : "running"), collection: STUB_COL, status: pst })
        }
        if (method === "topup") {
            if (String(a[0] || "") !== "request") return stubTopupInfo(state.mode)
            // The faucet's 20M reaches the public account before the next status read.
            if (state.mode === "topup-arrived") state.pubBal = String(Number(state.pubBal) + 20000000)
            return stubTopupReply(state.mode)
        }
        if (method === "approve_request") {
            var aid = String(a[0] || "")
            var r = state.requests[aid]
            if (!r) return envErr("No such request.")
            if (r.kind === "connect") {
                state.connected = true
                r.state = "approved"
                r.accounts = ["Public/" + STUB_PUB, "Private/" + STUB_PRIV]
            } else if (r.kind === "private_call") {
                state.holdsNft = true
                state.pubBal = "3500000"
                state.privBal = "9500000"
                r.state = "done"
                r.tx = STUB_TX
                r.block = 42
            } else if (r.kind === "membership_proof") {
                r.state = "done"
                r.status = { state: "ready", proof: { gate: STUB_GATE, slot: STUB_SLOT, not_before: 1000, expires_at: 4600000, tx_hash: STUB_TX, block: 50 } }
            } else if (r.kind === "call") {
                if (state.roomTotal >= state.roomCap) {
                    r.state = "failed"
                    r.error = "room: full"
                    return envOk(r)
                }
                var act = decodeStubRoomAct(r.instructionHex)
                var uClean = String(act.username || "")
                if (uClean !== "") {
                    var uv = validateStubUsernameLabel(uClean)
                    if (!uv.ok || uv.normalized !== uClean) {
                        r.state = "failed"
                        r.error = "room: bad username"
                        return envOk(r)
                    }
                    if (state.takenUsernames[uClean]) {
                        r.state = "failed"
                        r.error = "room: username taken"
                        return envOk(r)
                    }
                }
                var nextNum = state.roomTotal + 1
                var ts = 1797451200000
                var blk = 20455
                var newEntry = {
                    number: nextNum,
                    actor: STUB_PUB,
                    slot: act.slot,
                    message: act.message,
                    username: uClean,
                    blockTimeMs: ts,
                    blockId: blk
                }
                state.roomEntries.push(newEntry)
                indexEntry(newEntry)
                state.roomTotal = nextNum
                state.entered = true
                state.entryNumber = nextNum
                state.pubBal = "2050000"
                state.privBal = "4900000"
                r.state = "done"
                r.tx = STUB_TX
                r.block = blk
                r.result = { number: nextNum, message: act.message, username: uClean, block_time_ms: ts, block_id: blk }
            }
            return envOk(r)
        }
        if (method === "reject_request") {
            var jid = String(a[0] || "")
            var rr = state.requests[jid]
            if (!rr) return envErr("No such request.")
            rr.state = "rejected"
            if (rr.kind === "membership_proof") rr.status = { state: "rejected" }
            return envOk(rr)
        }
        if (method === "request_status" || method === "membership_proof_status") {
            var sid = String(a[0] || "")
            return state.requests[sid] ? envOk(state.requests[sid]) : envErr("No such request.")
        }
        if (method === "cancel_request" || method === "cancel_membership_proof") {
            var xid = String(a[0] || "")
            if (state.requests[xid]) {
                state.requests[xid].state = "cancelled"
                if (state.requests[xid].kind === "membership_proof") state.requests[xid].status = { state: "cancelled" }
                return envOk(state.requests[xid])
            }
            return envErr("No such request.")
        }
        if (method === "read") {
            return handleRead(String(a[0] || ""), String(a[1] || "[]"))
        }
        if (method === "art_pixels") {
            var artRes = stubArtPixels(a[0])
            return artRes.ok ? envOk(artRes.value) : envErr(artRes.error)
        }
        if (method === "username_check") {
            var chk = validateStubUsernameLabel(a[0])
            if (!chk.ok) {
                var badVal = {
                    name: chk.normalized,
                    valid: false,
                    error: chk.error,
                    taken: false,
                    taken_by: null,
                    taken_actor: null,
                    room_error: null,
                    lns: { status: "skipped", error: null }
                }
                return JSON.stringify({
                    ok: true,
                    success: true,
                    name: badVal.name,
                    valid: false,
                    error: badVal.error,
                    taken: false,
                    taken_by: null,
                    taken_actor: null,
                    room_error: null,
                    lns: badVal.lns,
                    value: badVal
                })
            }
            var takenHit = state.takenUsernames[chk.normalized] || null
            var lnsInfo
            if (takenHit) {
                lnsInfo = { status: "skipped", error: null }
            } else if (chk.normalized.length <= 4) {
                lnsInfo = { status: "locked", error: null }
            } else if (STUB_LNS_HELD[chk.normalized]) {
                lnsInfo = { status: "taken", error: null }
            } else {
                lnsInfo = { status: "free", error: null }
            }
            var okVal = {
                name: chk.normalized,
                valid: true,
                error: "",
                taken: takenHit !== null,
                taken_by: takenHit ? takenHit.number : null,
                taken_actor: takenHit ? takenHit.actor : null,
                room_error: null,
                lns: lnsInfo
            }
            return JSON.stringify({
                ok: true,
                success: true,
                name: okVal.name,
                valid: true,
                error: "",
                taken: okVal.taken,
                taken_by: okVal.taken_by,
                taken_actor: okVal.taken_actor,
                room_error: null,
                lns: okVal.lns,
                value: okVal
            })
        }
        if (method === "start") {
            var op = String(a[0] || "")
            if (op === "install") {
                var jidInstall = nextId("install")
                var wasOutdated = state.helperOutdated
                state.helperOutdated = false
                state.proverReady = true
                state.jobs[jidInstall] = {
                    ok: true,
                    id: jidInstall,
                    op: "install",
                    state: "done",
                    step: "done",
                    words: wasOutdated ? "Proving tools updated." : "Proving tools installed.",
                    error: null
                }
                return JSON.stringify({ ok: true, job_id: jidInstall })
            }
            if (op === "nft_send") {
                var sendArgs = JSON.parse(String(a[1]))
                var gone = state.heldCopies.filter(function(c) { return c.holding === sendArgs.holding })[0]
                state.heldCopies = state.heldCopies.filter(function(c) { return c !== gone })
                state.sentCopies = [{ name: gone.name, copy_number: gone.copy_number, holding: gone.holding, to: STUB_SEND_TO, block: 37026 }]
                var jidSend = nextId("send")
                state.jobs[jidSend] = { ok: true, id: jidSend, op: "nft_send", state: "done", words: "Sent. " + gone.name + " #" + gone.copy_number + " is in its new account." }
                return JSON.stringify({ ok: true, job_id: jidSend })
            }
            if (state.helperOutdated && (op === "claim" || op === "enter" || op === "collection_create" || op === "collection_claim")) {
                return JSON.stringify({
                    ok: false,
                    prover_missing: true,
                    helper_outdated: true,
                    error: "The Logos Pioneers helper is out of date. Press Update proving tools."
                })
            }
            // Without the proving tools the core refuses a create or claim at its start (0.8.0):
            // nothing is asked, saved or sent (a claim already sent is followed first, as in the
            // core). A Resume with only its listing left goes on.
            if (!state.proverReady && op === "collection_claim") {
                var sentArgs = {}
                try { sentArgs = JSON.parse(String(a[1] || "{}")) } catch (eSa) { sentArgs = {} }
                for (var si = 0; si < state.sentClaims.length; si++) {
                    if (state.sentClaims[si].config === sentArgs.config) {
                        return JSON.stringify({ ok: true, job_id: state.sentClaims[si].job_id, reused_not_seen_yet: true })
                    }
                }
                return JSON.stringify({ ok: false, prover_missing: true, helper_outdated: false, error: STUB_CLAIM_PROVER })
            }
            if (!state.proverReady && op === "collection_create") {
                var proverArgs = {}
                try { proverArgs = JSON.parse(String(a[1] || "{}")) } catch (ePa) { proverArgs = {} }
                var pc = state.pendingCreate
                var pcLeft = !!pc && String(pc.config || "").trim() === ""
                if (proverArgs.resume === true && pcLeft) {
                    var pcPaid = !!pc.faucet_tx || !!pc.faucet_request || String(pc.step || "faucet") !== "faucet"
                    return JSON.stringify({ ok: false, prover_missing: true, helper_outdated: false,
                        error: pcPaid ? STUB_RESUME_PROVER_PAID : STUB_RESUME_PROVER })
                }
                if (proverArgs.resume !== true && !pc) {
                    return JSON.stringify({ ok: false, prover_missing: true, helper_outdated: false, error: STUB_CREATE_PROVER })
                }
            }
            if (op === "collection_claim") {
                var claimArgs = {}
                try { claimArgs = JSON.parse(String(a[1] || "{}")) } catch (eCc) { claimArgs = {} }
                var jidClaim = nextId("col-claim")
                if (state.mode === "faucet-refused") {
                    state.jobs[jidClaim] = {
                        ok: true,
                        id: jidClaim,
                        op: "collection_claim",
                        state: "failed",
                        step: "failed",
                        words: "This account already received claim fees for this collection.",
                        tx: null,
                        block: null,
                        result: { status: 409, refused: true },
                        error: "This account already received claim fees for this collection."
                    }
                    return JSON.stringify({ ok: true, job_id: jidClaim })
                }
                var targetCol = null
                for (var ci = 0; ci < state.collections.length; ci++) {
                    if (state.collections[ci].config === claimArgs.config) targetCol = state.collections[ci]
                }
                if (!targetCol) {
                    return JSON.stringify({ ok: false, error: "This collection is not listed." })
                }
                targetCol.minted = Number(targetCol.minted || 0) + 1
                if (targetCol.minted >= targetCol.copies) targetCol.sold_out = true
                var newCopy = {
                    config: targetCol.config,
                    definition: targetCol.definition,
                    name: targetCol.name,
                    uri: targetCol.uri,
                    holding: STUB_HOLDING_2,
                    copy_number: targetCol.minted,
                    tx: STUB_TX,
                    block: 20455,
                    verified_on_chain: true
                }
                state.heldCopies.push(newCopy)
                state.jobs[jidClaim] = {
                    ok: true,
                    id: jidClaim,
                    op: "collection_claim",
                    state: "done",
                    step: "done",
                    words: "You hold copy #" + newCopy.copy_number + " of " + targetCol.name + ".",
                    tx: STUB_TX,
                    block: 20455,
                    result: newCopy,
                    error: null
                }
                return JSON.stringify({ ok: true, job_id: jidClaim })
            }
            if (op === "collection_create") {
                var createArgs = {}
                try { createArgs = JSON.parse(String(a[1] || "{}")) } catch (eCr) { createArgs = {} }
                if (createArgs.resume !== true && state.pendingCreate) {
                    return JSON.stringify({ ok: false, pending_create: true, error: "Finish or discard the collection you started first." })
                }
                var jidCreate = nextId("col-create")
                var cname = String(createArgs.name || (state.pendingCreate ? state.pendingCreate.name : "New Collection"))
                var ccopies = Number(createArgs.copies || (state.pendingCreate ? state.pendingCreate.copies : 10))
                var created = {
                    config: STUB_COL_CFG_NEW,
                    definition: STUB_COL_DEF_NEW,
                    master: STUB_COL_DEF_NEW,
                    creator: STUB_PUB,
                    name: cname,
                    uri: STUB_ART_CID,
                    copies: ccopies,
                    supply: String(ccopies + 1),
                    minted: 0,
                    sold_out: false,
                    listed_at: "2026-12-20T13:00:00Z"
                }
                state.collections.push(created)
                state.pendingCreate = null
                state.jobs[jidCreate] = {
                    ok: true,
                    id: jidCreate,
                    op: "collection_create",
                    state: "done",
                    step: "done",
                    words: cname + " is now listed.",
                    tx: STUB_TX,
                    block: 20460,
                    result: created,
                    error: null
                }
                return JSON.stringify({ ok: true, job_id: jidCreate })
            }
            if (op === "finisher_claim") {
                var jidFin = nextId("finisher")
                var finJob = { ok: true, id: jidFin, op: "finisher_claim", tx: null, block: null, error: null }
                if (state.mode === "finisher-claiming" || state.mode === "finisher-duplicate") {
                    finJob.state = "running"
                    finJob.step = state.mode === "finisher-duplicate" ? "holding" : "asking"
                    finJob.words = state.mode === "finisher-duplicate" ? "Opening your NFT holding…" : "The referee is replaying your run…"
                    finJob.result = { game_id: STUB_GAME_ID }
                } else if (state.mode === "finisher-stopped") {
                    // The network never answered while the holding was opened: stopped, nothing
                    // paid for the holding, the run record already stored, so the answer is "working".
                    finJob.state = "failed"
                    finJob.step = "failed"
                    finJob.words = STUB_HOLDING_STOPPED
                    finJob.error = STUB_HOLDING_STOPPED
                    finJob.result = { game_id: STUB_GAME_ID, code: "", replay_cid: STUB_LIST_CID, holding: STUB_FIN_HOLD,
                        can_retry: true, answer: stubAnswer(true, "working", STUB_HOLDING_STOPPED.replace(" Nothing was paid for it.", "") + " Go on from Logos Pioneers → Collections: nothing is paid twice.", STUB_LIST_CID) }
                    state.finClaims = [finClaim({ holding_open: false, can_retry: true, message: STUB_HOLDING_STOPPED })]
                } else if (state.mode === "finisher-ended") {
                    // The referee's list could not be read before anything was paid: refused, so
                    // the sheet ends (one answer per request).
                    finJob.state = "failed"
                    finJob.step = "failed"
                    finJob.words = STUB_GAMES_UNREACHABLE
                    finJob.error = STUB_GAMES_UNREACHABLE
                    finJob.result = { game_id: STUB_GAME_ID, code: "", replay_cid: "", holding: "", can_retry: true,
                        answer: stubAnswer(false, "refused", STUB_GAMES_UNREACHABLE) }
                    state.finClaims = [finClaim({ replay_cid: "", holding: "", holding_open: false, can_retry: true,
                        message: STUB_GAMES_UNREACHABLE, answer: null })]
                } else if (state.mode === "finisher-refused") {
                    var nw = "The referee replayed your run and it did not finish the game, so it can't earn a Finisher NFT. Finish the whole game in LNS Browser and claim again."
                    finJob.state = "failed"
                    finJob.step = "failed"
                    finJob.words = nw
                    finJob.error = nw
                    finJob.result = { game_id: STUB_GAME_ID, code: "NOT_WON", replay_cid: STUB_LIST_CID, can_retry: false,
                        answer: stubAnswer(true, "working", nw, STUB_LIST_CID) }
                    state.finClaims = [finClaim({ code: "NOT_WON", message: nw })]
                } else {
                    // The NFT the sheet offered (0.8.1).
                    var sargs = {}
                    try { sargs = JSON.parse(String(a[1] || "{}")) } catch (eSa) { sargs = {} }
                    var vw = "Verified. Your " + (sargs.nft === "completion" ? "Completion" : "Finisher")
                        + " NFT #2 is on its way: see Logos Pioneers → Collections."
                    finJob.state = "done"
                    finJob.step = "done"
                    finJob.words = vw
                    finJob.result = { game_id: STUB_GAME_ID, state: "verified", number: 2, replay_cid: STUB_LIST_CID,
                        holding: STUB_FIN_HOLD, config: STUB_FIN_CFG, message: vw,
                        answer: stubAnswer(true, "verified", vw, STUB_LIST_CID, 2) }
                    state.finClaims = [finClaim({ state: "sent", number: 2, message: vw,
                        note: "You finished Gauntlet Run: your Finisher NFT is being printed on chain." })]
                }
                state.jobs[jidFin] = finJob
                return JSON.stringify({ ok: true, job_id: jidFin })
            }
            return JSON.stringify({ ok: false, error: "Stub start not implemented: " + op })
        }
        if (method === "finisher") {
            var fop = String(a[0] || "")
            var fargs = {}
            try { fargs = JSON.parse(String(a[1] || "{}")) } catch (eFa) { fargs = {} }
            if (fop === "quote") {
                if (state.mode === "finisher-root-refused") {
                    return JSON.stringify({ ok: false, message: STUB_ROOT_FORM, answer: stubAnswer(false, "refused", STUB_ROOT_FORM) })
                }
                if (state.mode === "finisher-already") {
                    // The copy is held already: no price, the game named as the referee lists it.
                    return JSON.stringify({ ok: true, already: true, game_id: STUB_GAME_ID, title: "Gauntlet Run",
                        state: "landed", number: 2, replay_cid: STUB_LIST_CID, message: STUB_ALREADY_HELD,
                        answer: stubAnswer(true, "landed", STUB_ALREADY_HELD, STUB_LIST_CID, 2) })
                }
                var flen = String(fargs.replay || "").length
                var fstorage = 3000000 + 21 * flen
                var ftotal = fstorage + 2000000
                var fbal = Number(state.pubBal || 0)
                if (COMPLETION_MODES.indexOf(state.mode) >= 0) {
                    // Santa Run, which has both NFTs: a run without Continue is offered the
                    // Completion NFT; one with Continue the Finisher NFT, and the sheet says why.
                    var fcmp = state.mode !== "completion-continue"
                    return JSON.stringify({
                        ok: true, already: false, game_id: STUB_SANTA_GAME_ID, title: "Santa Run",
                        name: "santarun", root: String(fargs.game_root || ""), account: STUB_PUB,
                        balance: String(state.pubBal || "0"), enough: fbal >= ftotal,
                        costs: stubQuoteCosts(fstorage, 2000000, flen, true),
                        reuse_replay: false, reuse_holding: false, replay_chars: flen, replay_bytes: flen,
                        nft: fcmp ? "completion" : "finisher", completion: fcmp,
                        reason: fcmp ? "completion" : "continue", clean_run: fcmp,
                        collection: fcmp
                            ? { config: STUB_CMP_CFG, definition: STUB_CMP_DEF, name: "Santa Run Completion",
                                uri: STUB_ART_CID, description: STUB_CMP_DESCRIPTION, minted: 1, copies: 100000 }
                            : { config: STUB_SANTA_FIN_CFG, definition: STUB_SANTA_FIN_DEF, name: "Santa Run Finishers",
                                uri: STUB_ART_CID, description: STUB_SANTA_FIN_DESCRIPTION, minted: 3, copies: 100000 }
                    })
                }
                return JSON.stringify({
                    // The referee's name for the game (the core never uses the asking app's title).
                    ok: true, already: false, game_id: STUB_GAME_ID, title: "Gauntlet Run",
                    name: "gauntletrun", root: String(fargs.game_root || ""), account: STUB_PUB,
                    balance: String(state.pubBal || "0"), enough: fbal >= ftotal,
                    // "finisher-sheet-short": the chain's base fees couldn't be read, so only the caps.
                    costs: stubQuoteCosts(fstorage, 2000000, flen, state.mode !== "finisher-sheet-short"),
                    reuse_replay: false, reuse_holding: false, replay_chars: flen, replay_bytes: flen,
                    nft: "finisher", completion: false, reason: "", clean_run: true,
                    collection: { config: STUB_FIN_CFG, definition: STUB_FIN_DEF, name: "Gauntlet Run Finishers",
                        uri: STUB_ART_CID, description: STUB_FIN_DESCRIPTION, minted: 1, copies: 100000 }
                })
            }
            if (fop === "claims") {
                // The referee's names for the games it last listed (0.7.2).
                var ftitles = {}
                ftitles[STUB_GAME_ID] = "Gauntlet Run"
                ftitles[STUB_SANTA_GAME_ID] = "Santa Run"
                return JSON.stringify({ ok: true, claims: state.finClaims, titles: ftitles })
            }
            if (fop === "balance") {
                return JSON.stringify({ ok: true, account: STUB_PUB, balance: String(state.pubBal || "0") })
            }
            if (fop === "status") {
                var fc = state.finClaims.length > 0 ? state.finClaims[0] : null
                return fc ? JSON.stringify({ ok: true, claim: fc }) : JSON.stringify({ ok: false, error: "No Finisher claim is saved for this game." })
            }
            if (fop === "copies") {
                // The referee's list of printed copies (0.8.1): Santa Run's in the view screens; it
                // can't be reached in "collection-view-nolist"; no list for any other game.
                var cgame = String(fargs.game_id || "").trim().toLowerCase()
                if (!/^[0-9a-f]{32}$/.test(cgame)) {
                    return JSON.stringify({ ok: false, message: "This collection names no valid game, so its printed copies can't be listed." })
                }
                if (state.mode === "collection-view-nolist") return JSON.stringify({ ok: false, message: STUB_COPIES_UNREACHABLE })
                // A game NFT's list (version 2, 0.9.0): number, holding, rows and a block when known.
                if (cgame === STUB_DARTS_GAME_ID && ROWS_VIEW_MODES.indexOf(state.mode) >= 0) {
                    return JSON.stringify({ ok: true, game_id: cgame, collection: STUB_DARTS_DEF, printed: "3",
                        copies: STUB_DARTS_PRINTED, dropped: "0" })
                }
                if (cgame !== STUB_SANTA_GAME_ID || VIEW_MODES.indexOf(state.mode) < 0) {
                    return JSON.stringify({ ok: true, game_id: cgame, copies: [], none: true })
                }
                return JSON.stringify({ ok: true, game_id: cgame, collection: STUB_CMP_DEF, printed: "5",
                    copies: ANIM_VIEW_MODES.indexOf(state.mode) >= 0 ? STUB_ANIM_PRINTED : STUB_VIEW_PRINTED, dropped: "0" })
            }
            return JSON.stringify({ ok: false, error: "Unknown finisher operation. Expected quote, status, claims, balance, or copies." })
        }
        if (method === "collections_list") {
            // "claim-refused-prover": the list can't be loaded (as when the chain isn't answering).
            if (state.mode === "claim-refused-prover") return JSON.stringify({ ok: false })
            return JSON.stringify({
                ok: true,
                collections: state.collections,
                dropped: 0,
                create_amount: "15000000",
                claim_amount: "5000000",
                creates_per_account: "3",
                per_copy: {
                    available: perCopyMode,
                    mint_v2: perCopyMode,
                    helper_ready: perCopyMode,
                    faucet_prices: perCopyMode,
                    max_pictures: 1000,
                    max_picture_stored_bytes: 262144,
                    create_per_picture: perCopyMode ? "1000000" : null,
                    create_max_paid_pictures: perCopyMode ? "100" : null,
                    create_overhead: "6000000",
                    create_per_byte: "21",
                    create_amount: "15000000"
                }
            })
        }
        if (method === "nft_send") {
            var ask = {}
            try { ask = JSON.parse(String(a[1] || "{}")) } catch (e) { ask = {} }
            if (!ask.to) return JSON.stringify({ ok: true, link: STUB_SEND_LINK })
            if (state.mode === "copy-send-refused") return JSON.stringify({ ok: false, code: "not_ready", message: "That account isn't ready for this collection yet.", link: STUB_SEND_LINK })
            var asked = state.heldCopies.filter(function(c) { return c.holding === ask.holding })[0]
            return JSON.stringify({ ok: true, name: asked.name, copy_number: asked.copy_number, holding: asked.holding,
                to: String(ask.to).replace("Public/", ""), link: STUB_SEND_LINK, balance: state.mode === "copy-send-short" ? "1200" : "24500000",
                enough: state.mode !== "copy-send-short", total: "687400", likely: "218400", earlier: false })
        }
        if (method === "collections_state") {
            for (var sc = 0; state.mode === "copy-sending" && sc < state.heldCopies.length; sc++) {
                if (state.heldCopies[sc].holding === STUB_VIEW_HOLD_CMP) state.heldCopies[sc].sending = { to: STUB_SEND_TO, message: STUB_SEND_WAITS }
            }
            return JSON.stringify({
                ok: true,
                copies: state.heldCopies,
                pending_create: state.pendingCreate,
                sent_claims: state.sentClaims,
                sent_copies: state.sentCopies || []
            })
        }
        if (method === "clear_pending_create") {
            state.pendingCreate = null
            return JSON.stringify({ ok: true })
        }
        // A piece's file (0.12.1): one small PNG, and a save that always works.
        if (method === "mint" && a[0] === "claimed") {
            var mine = (state.heldCopies || []).filter(function(c) { return c && c.holding === JSON.parse(a[1]).holding })[0] || {}
            return JSON.stringify({ ok: true, answer: { ok: true, state: "landed", number: mine.copy_number, row: mine.row, piece: mine.piece }, draw: "drawn", settled: true })
        }
        if (method === "piece_png") return JSON.stringify({ ok: true, name: "Skulls #" + (Number(a[1]) + 1), bytes: 68, png: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==" })
        if (method === "piece_save") return JSON.stringify({ ok: true, file: "Skulls-" + (Number(a[1]) + 1) + ".png", path: "/stub/Downloads/Skulls-" + (Number(a[1]) + 1) + ".png" })
        if (method === "share_x") return JSON.stringify({ ok: true })
        if (method === "cid_pixels") {
            // cid://LIST#N: copy N's own picture on a per-copy collection.
            var pxRef = String(a[0] || "")
            // cid://FILE#row=N: a random collection's piece, with its traits.
            var pxRow = /^(.*)#row=(\d+)$/.exec(pxRef)
            if (pxRow) {
                var pc = stubCopyArtPixels(String(a[1] || "160"), Number(pxRow[2]) % 90 + 1)
                if (pc.ok === true) pc = JSON.parse(JSON.stringify(pc))
                if (pc.ok === true) pc.value.piece = { row: Number(pxRow[2]), of: 1111, name: "Skulls #" + (Number(pxRow[2]) + 1), own_name: false, traits: [
                    { name: "Background", value: "Dusk", share: "139 of 1,111" }, { name: "Bone", value: "Ivory", share: "402 of 1,111" }, { name: "Eyes", value: "Ember", share: "88 of 1,111" }, { name: "Crown", value: "Gold", share: "12 of 1,111" }] }
                return JSON.stringify({ ok: pc.ok === true, success: pc.ok === true, value: pc.value || null, error: pc.ok === true ? null : pc.error })
            }
            var hashAt = pxRef.lastIndexOf("#")
            var pxBase = hashAt > 0 ? pxRef.slice(0, hashAt) : pxRef
            var pxCopy = hashAt > 0 ? parseInt(pxRef.slice(hashAt + 1), 10) : 0
            var pxIsList = pxBase === STUB_LIST_CID
            // Santa Run Christmas's animated pictures (0.8.2): the core's own answer, any size.
            if (Object.prototype.hasOwnProperty.call(STUB_ANIM_PIXELS, pxBase)) {
                return JSON.stringify({ ok: true, success: true, value: STUB_ANIM_PIXELS[pxBase], error: null })
            }
            // A Completion copy's own picture (0.8.1): 384 × 384 with a transparent ground.
            if (pxBase === STUB_CMP_PICTURE || STUB_VIEW_PICTURE_LOOKS[pxBase]) {
                var elf = stubCompletionPixels(String(a[1] || "160"), STUB_VIEW_PICTURE_LOOKS[pxBase] || "elf")
                var elfVal = null
                if (elf.ok === true) {
                    elfVal = {}
                    var ek = Object.keys(elf.value)
                    for (var ei = 0; ei < ek.length; ei++) elfVal[ek[ei]] = elf.value[ek[ei]]
                    elfVal.source_width = 384
                    elfVal.source_height = 384
                }
                return JSON.stringify({ ok: elf.ok === true, success: elf.ok === true, value: elfVal, error: elf.ok === true ? null : elf.error })
            }
            // As in the core: #0 on a list = number not known yet, no picture.
            if (pxIsList && hashAt > 0 && pxCopy === 0) {
                return JSON.stringify({ ok: false, success: false, value: null, error: "This copy's number isn't known yet." })
            }
            // A #N on a one-picture cid is ignored, as in the core.
            var pxRes = pxIsList ? stubCopyArtPixels(String(a[1] || "160"), pxCopy > 0 ? pxCopy : 1) : stubArtPixels(String(a[1] || "160"))
            var pxVal = null
            if (pxRes.ok === true) {
                pxVal = {}
                var pk = Object.keys(pxRes.value)
                for (var pi = 0; pi < pk.length; pi++) pxVal[pk[pi]] = pxRes.value[pk[pi]]
                pxVal.source_width = 800
                pxVal.source_height = 800
                if (pxIsList) pxVal.list = { cid: STUB_LIST_CID.slice(6), copy: pxCopy > 0 ? pxCopy : 1, count: STUB_LIST_COUNT }
            }
            return JSON.stringify({
                ok: pxRes.ok === true,
                success: pxRes.ok === true,
                value: pxVal,
                error: pxRes.ok === true ? null : (pxRes.error || "stub art error")
            })
        }
        if (method === "portraits_generate") {
            var pgProblem = stubSeedProblem(a[0])
            if (pgProblem !== "") return JSON.stringify({ ok: false, error: pgProblem })
            var pgCount = parseInt(String(a[1] || ""), 10)
            if (!(pgCount >= 1 && pgCount <= 100)) return JSON.stringify({ ok: false, error: "Portraits: a whole number from 1 to 100." })
            // The fixture holds the first 12 portraits of its seed (and one more for Replace).
            var pgN = Math.min(pgCount, 12)
            var pgList = STUB_PORTRAITS.slice(0, pgN)
            return JSON.stringify({ ok: true, seed: STUB_PORTRAITS_SEED, count: pgN, last_draw: pgList[pgN - 1].draw, portraits: pgList })
        }
        if (method === "portraits_replace") {
            var prArgs = {}
            try { prArgs = JSON.parse(String(a[1] || "{}")) } catch (ePr) { prArgs = {} }
            var prKeep = Array.isArray(prArgs.keep) ? prArgs.keep : []
            for (var pri = 0; pri < STUB_PORTRAITS.length; pri++) {
                var cand = STUB_PORTRAITS[pri]
                if (cand.draw > Number(prArgs.after) && prKeep.indexOf(cand.draw) < 0) {
                    return JSON.stringify({ ok: true, portrait: cand, last_draw: cand.draw })
                }
            }
            return JSON.stringify({ ok: false, error: "Could not find a different portrait for this seed." })
        }
        if (method === "portraits_save") {
            var psDraws = []
            try { psDraws = JSON.parse(String(a[1] || "[]")) } catch (ePs) { psDraws = [] }
            if (!Array.isArray(psDraws) || psDraws.length === 0 || psDraws.length > 100) {
                return JSON.stringify({ ok: false, error: "A collection from Portraits has 1 to 100 pictures." })
            }
            var psPaths = []
            var psSizes = []
            var psTotal = 0
            for (var psi = 0; psi < psDraws.length; psi++) {
                var psP = stubPortraitByDraw(psDraws[psi])
                if (psP === null) return JSON.stringify({ ok: false, error: "That draw number is out of range." })
                var nn = String(psi + 1)
                while (nn.length < 3) nn = "0" + nn
                psPaths.push(STUB_PORTRAITS_FOLDER + "/portrait-" + nn + ".png")
                psSizes.push(psP.png_bytes)
                psTotal += psP.png_bytes
            }
            state.portraitsSaved = psDraws
            return JSON.stringify({
                ok: true,
                seed: STUB_SAVE_12.seed,
                folder: STUB_PORTRAITS_FOLDER,
                paths: psPaths,
                sizes: psSizes,
                total_bytes: psTotal,
                name: STUB_SAVE_12.name,
                description: STUB_SAVE_12.description,
                counts: STUB_SAVE_12.counts
            })
        }
        if (method === "prepare_picture") {
            // A portrait saved by portraits_save: its own picture.
            var ppPath = String(a[0] || "")
            if (ppPath.indexOf(STUB_PORTRAITS_FOLDER + "/portrait-") === 0 && Array.isArray(state.portraitsSaved)) {
                var ppIdx = parseInt(ppPath.slice(ppPath.lastIndexOf("-") + 1), 10) - 1
                var ppP = ppIdx >= 0 && ppIdx < state.portraitsSaved.length ? stubPortraitByDraw(state.portraitsSaved[ppIdx]) : null
                if (ppP !== null) {
                    var ppPx = stubPortraitPreview(ppP)
                    return JSON.stringify({
                        ok: true,
                        path: ppPath,
                        filename: ppPath.slice(ppPath.lastIndexOf("/") + 1),
                        mime: "image/png",
                        size: ppP.png_bytes,
                        stored_size: ppP.png_bytes,
                        compressed: false,
                        pieces: 1,
                        width: ppPx.width,
                        height: ppPx.height,
                        source_width: 240,
                        source_height: 240,
                        rgba_b64: ppPx.rgba_b64
                    })
                }
            }
            if (state.helperOutdated) {
                return JSON.stringify({
                    ok: false,
                    helper_outdated: true,
                    error: "The Logos Pioneers helper is out of date. Press Update proving tools."
                })
            }
            var p = String(a[0] || "/home/example/Pictures/orbit.png")
            var px = stubArtPixels("128").value
            var pSlash = p.lastIndexOf("/")
            return JSON.stringify({
                ok: true,
                path: p,
                filename: pSlash >= 0 ? p.slice(pSlash + 1) : p,
                mime: "image/png",
                size: 37088,
                stored_size: 33573,
                compressed: true,
                pieces: 1,
                width: px.width,
                height: px.height,
                source_width: 800,
                source_height: 800,
                rgba_b64: px.rgba_b64
            })
        }
        if (method === "verify_cid") {
            var pxv = stubArtPixels("128").value
            return JSON.stringify({
                ok: true,
                cid: STUB_ART_CID.slice(6),
                uri: STUB_ART_CID,
                mime: "image/png",
                stored_size: 33573,
                width: pxv.width,
                height: pxv.height,
                source_width: 800,
                source_height: 800,
                rgba_b64: pxv.rgba_b64
            })
        }
        if (method === "job") {
            var qid = String(a[0] || "")
            if (state.jobs[qid]) {
                return JSON.stringify(state.jobs[qid])
            }
            return JSON.stringify({ ok: false, error: "No such job." })
        }
        if (method === "reverse") {
            return stubReverseReply(a[0])
        }
        return envErr("Stub method not implemented: " + method)
    }

    function handleNames(method, args) {
        var a = args || []
        if (!state.namesInstalled) {
            return "unknown module: names"
        }
        if (method === "get_config") {
            return envOk({
                sequencer: "https://testnet.lez.logos.co",
                zone: {
                    id: "testnet04",
                    zone_id: STUB_ZONE_ID,
                    channel: STUB_CHANNEL,
                    home: true
                },
                module_version: "0.25.0",
                features: ["request_access_with", "sent_state", "call_reads_clock", "reverse"],
                wallet_sdk: { name: "names-wallet", version: "1.1", app: "names_ui" }
            })
        }
        if (method === "reverse") {
            return stubReverseReply(a[0])
        }
        if (method === "granted_accounts") {
            return envOk({
                connected: true,
                accounts: [
                    { account: "Public/" + STUB_NAMES_PUB, account_kind: "public" },
                    { account: "Private/" + STUB_NAMES_PRIV, account_kind: "private" }
                ]
            })
        }
        if (method === "account_balances") {
            return envOk([
                { account: "Public/" + STUB_NAMES_PUB, account_kind: "public", balance: "25000000", updating: false, error: null },
                { account: "Private/" + STUB_NAMES_PRIV, account_kind: "private", balance: "0", updating: false, error: null }
            ])
        }
        if (method === "request_membership_proof") {
            return envErr("on-chain use isn't built in this wallet yet: ask for an off-chain proof (no `onchain`)")
        }
        return envErr("Names stub: " + method)
    }

    return {
        callModule: function(moduleName, method, args) {
            if (moduleName === "names") return handleNames(method, args)
            if (moduleName === "logos_pioneers_core") return handleCore(method, args)
            return "unknown module: " + moduleName
        },
        callModuleAsync: function(moduleName, method, args, cb) {
            // "syncing": room reads are still on their way (the screen says "Reading the room…").
            if (state.syncing && moduleName !== "names" && method === "read") return
            var res = moduleName === "names" ? handleNames(method, args) : handleCore(method, args)
            if (cb) cb(res)
        },
        request: function(intent, payload, cb) {
            if (cb) cb({ ok: true })
        }
    }
}
