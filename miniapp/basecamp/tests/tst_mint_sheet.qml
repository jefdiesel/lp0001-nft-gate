// The mint sheet with real presses: qmltestrunner -import … -input tests/tst_mint_sheet.qml
import QtQuick
import QtTest
import "../qml"

Item {
    id: stage
    width: 900; height: 760
    QtObject {
        id: fake
        property var calls: []
        property var answers: []
        property var forward: []
        function bringForward(app) { forward = forward.concat([app]) }
        // method or "mint"/"start"/"job" -> a list of replies, the last one kept.
        property var replies: ({})
        function parseJson(raw) { try { return JSON.parse(raw) } catch (e) { return null } }
        function mintFaucetAccount(a) { return "key-of-" + a }
        property var paid: []
        property var tell: null
        property int stopped: 0
        function payFromNames(account, amount, say) { paid = paid.concat([[account, amount]]); tell = say }
        function stopNamesPayment() { stopped += 1 }
        function respondTo(id, data) { answers = answers.concat([[id, data]]) }
        function callModule(module, method, args, done) {
            calls = calls.concat([[method].concat(args)])
            var list = replies[method] || []
            var r = list.length > 1 ? list.shift() : list[0]
            Qt.callLater(function() { done(r === undefined ? "" : JSON.stringify(r)) })
        }
        property var somewhere: ({ ok: false, error: "unavailable" })
        property var told: null
        function askSomewhere(params, answered) { told = params; var r = somewhere; Qt.callLater(function() { answered(r) }) }
        function count(method) { return calls.filter(function(c) { return c[0] === method }).length }
    }
    Component { id: comp; MintRequestSheet { width: stage.width; height: stage.height; picture: Component { Rectangle { color: "#3a5a40" } } coreModule: "core"; faucetUrl: "http://f"; host: fake } }
    TestCase {
        name: "MintSheet"; when: windowShown
        property var it
        readonly property var asked: ({ version: "1", config: "Cfg", prompt: "Pink mohawk, 3D glasses!" })
        function quote(enough) { return { ok: true, account: "2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD", balance: "50000000", enough: enough, total: "3000000", likely: "900000", prompt: asked.prompt,
            collection: { name: "Zombies", description: "Type a zombie, own it.", minted: 12, copies: 10000 } } }
        function reply(ok, state, message) { return { ok: ok, state: state, message: message, prompt: asked.prompt, number: 13, holding: "H" } }
        function init() { fake.calls = []; fake.answers = []; fake.forward = []; fake.replies = ({}); fake.paid = []; fake.tell = null; fake.stopped = 0; stage.width = 900; stage.height = 760; it = createTemporaryObject(comp, stage); verify(!it.visible) }
        function find(item, words) {
            if (!item.visible) return null
            if (item.label === words && item.pressed || item.text === words) return item
            for (var i = 0; i < item.children.length; i++) { var hit = find(item.children[i], words); if (hit) return hit }
            return null
        }
        function press(words) { var hit = find(it, words); verify(hit, words + " shows"); wait(30); mouseClick(hit) }
        function ask() { it.open("r1", asked, "zombies_ui") }

        function test_claims() {
            fake.replies = { mint: [quote(true)], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "running", words: "Claiming your NFT…" }, { ok: true, state: "done", result: { answer: reply(true, "landed", "You own Zombies #13.") } }] }
            ask(); verify(find(it, "Checking that this one is free…")); tryCompare(it, "phase", "ask")
            verify(find(it, "Claim this Zombies NFT?")); verify(find(it, "Pink mohawk, 3D glasses!")); verify(find(it, "12 of 10,000")); verify(find(it, "Free. Only the network fee is paid, about 900,000 LEZ."))
            press("Claim"); verify(find(it, "Claiming…") || it.phase === "claiming"); verify(!find(it, "Cancel"))
            tryCompare(it, "phase", "ended", 9000); verify(find(it, "You own Zombies #13.")); verify(find(it, "Zombies")); verify(!find(it, "Claim this Zombies NFT?"))
            compare(fake.answers.length, 1); compare(fake.answers[0][0], "r1"); compare(fake.answers[0][1].state, "landed"); compare(fake.count("start"), 1)
            press("Back to Zombies"); verify(!it.visible); compare(fake.answers.length, 1); compare(fake.forward, ["zombies_ui"])
            for (var c of fake.calls) for (var a of c) compare(typeof a, "string")
        }
        SignalSpy { id: landings; signalName: "landed" }
        // 0.12.0: a random collection: no words asked, its cover, then the piece that came out.
        function test_random_data() { return [{ tag: "drawn", row: 903 }, { tag: "not yet", row: null }] }
        function test_random(d) {
            var q = quote(true); q.random = true; q.collection = { name: "Skulls", uri: "cid://cover", minted: 6, copies: 1111 }
            fake.replies = { mint: [q], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "done", result: { answer: { ok: true, state: "landed", message: d.row === null ? "Your mint is on chain. Yours is still being drawn." : "You got Skulls #904.", config: "Cfg", number: 7, row: d.row, holding: "H", tx: "t" } } }] }
            it.open("r1", { version: "1", config: "Cfg" }, "skulls_ui"); verify(find(it, "Checking the collection…")); tryCompare(it, "phase", "ask")
            verify(find(it, "Claim this Skulls NFT?")); verify(find(it, "6 of 1,111")); verify(!find(it, "What you typed is public and stays on the NFT.")); compare(it.pictureUri, ""); verify(findChild(it, "mintMystery"))
            verify(find(it, "Which one you get is random. Your claim goes into a block first, which can take some minutes on the testnet. Your piece shows here about 3 minutes after that, once 3 more blocks are on top."))
            compare(JSON.parse(fake.calls[0][2]), { version: "1", config: "Cfg" })
            landings.target = it; landings.clear(); press("Claim"); tryCompare(it, "phase", "ended", 9000); verify(find(it, d.row === null ? "Your mint is on chain. Making sure it stays there before yours is shown: usually about 3 minutes. You can close this." : "You got Skulls #904.")); compare(fake.answers[0][1].row, d.row)
            compare(it.pictureUri, d.row === null ? "" : "cid://cover#row=903")
            verify(findChild(it, "mintNotDrawn").visible); compare(landings.count, d.row === null ? 1 : 0)
            compare(fake.calls.filter(function(c) { return c[0] === "cid_pixels" })[0][1], "cid://cover#row=0")
            it.pictureArt = { piece: { row: 903, of: 1111, traits: [{ name: "Bone", value: "Gold", share: "12 of 1,111" }] } }
            compare(landings.count, 1); compare(findChild(it, "mintNotDrawn").visible, d.row === null); compare(find(it, "7th of 1,111") !== null, d.row !== null); compare(find(it, "Gold (12 of 1,111)") !== null, d.row !== null)
            it.close(); verify(!it.visible); compare(fake.answers.length, 1)
        }
        // 0.12.1: no block for a while: it says so, and the sheet can be closed; the claim goes on.
        function test_slow_testnet() {
            var q = quote(true); q.random = true; q.collection = { name: "Skulls", uri: "cid://cover", minted: 6, copies: 1111 }
            fake.replies = { mint: [q], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "running", step: "checking", words: "Checking the collection…" }, { ok: true, state: "running", step: "claiming", words: "Claiming your NFT…" }] }
            it.slowAfterMs = 3000; it.open("r1", { version: "1", config: "Cfg" }, "skulls"); tryCompare(it, "phase", "ask"); press("Claim")
            tryVerify(function() { return find(it, "Claiming your NFT…") !== null }, 6000); verify(!find(it, "Close")); it.close(); verify(it.visible)
            tryVerify(function() { return find(it, "The testnet is slow right now. Your claim goes in with the next block. You can close this.") !== null }, 9000)
            press("Close"); verify(!it.visible); compare(fake.answers.length, 1); compare(fake.answers[0][1].state, "working"); compare(fake.forward, ["skulls"]); compare(it.jobId, "")
            it.open("r2", { version: "1", config: "Cfg" }, "skulls"); verify(!it.slow); tryCompare(it, "phase", "ask")
        }
        // 0.12.1: the piece that comes out after the answer still shows, with its buttons.
        function test_a_late_draw_shows_by_itself() {
            var q = quote(true); q.random = true; q.collection = { name: "Skulls", uri: "cid://cover", minted: 6, copies: 1111 }
            function now(row) { return { ok: true, answer: { ok: true, state: "landed", number: 7, row: row, piece: row === null ? null : "Skulls #1" } } }
            fake.replies = { mint: [q, now(null), now(0)], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "done", result: { answer: { ok: true, state: "landed", message: "Your mint is on chain. Yours is still being drawn.", config: "Cfg", number: 7, row: null, piece: null } } }], piece_save: [{ ok: false, state: "busy", error: "One moment, then press it again." }, { ok: true, file: "Skulls-1.png" }], share_x: [{ ok: true }], piece_png: [{ ok: true, png: "AAAA" }] }
            it.watchEveryMs = 2000; it.open("r1", { version: "1", config: "Cfg" }, "skulls"); tryCompare(it, "phase", "ask"); press("Claim"); tryCompare(it, "phase", "ended", 9000); verify(!find(it, "Download"))
            tryCompare(it, "pictureUri", "cid://cover#row=0", 15000); verify(findChild(it, "mintMystery"))
            it.pictureArt = { piece: { row: 0, of: 1111, name: "Skulls #1", traits: [] } }
            verify(find(it, "You got Skulls #1.")); wait(100); verify(!findChild(it, "mintMystery"))
            press("Download"); tryVerify(function() { return find(it, "One moment, then press it again.") !== null }); press("Download"); tryVerify(function() { return find(it, "Saved in your Downloads folder as Skulls-1.png.") !== null })
            press("Share on X"); tryVerify(function() { return find(it, "X opened in your browser. Nothing is posted until you post it there.") !== null })
            press("Share on Somewhere"); tryVerify(function() { return find(it, "Update Somewhere to share there.") !== null })
            fake.somewhere = { ok: true }; press("Share on Somewhere"); tryVerify(function() { return find(it, "Somewhere is open. If you had already started a post there, finish it and share again.") !== null })
            compare(fake.told, { version: "1", text: "I got Skulls #1 of 1,111, on Logos.", picture: ["AAAA"] })
            compare(fake.calls.filter(function(c) { return c[0] === "share_x" })[0][1], "I got Skulls #1 of 1,111, on Logos.")
            for (var c of fake.calls) for (var a of c) compare(typeof a, "string")
            press("Back to Skulls"); compare(fake.answers.length, 1)
        }
        // 0.12.2: the testnet replaced the claim's block after its piece was told.
        function test_a_replaced_block_shows_the_new_piece() {
            var q = quote(true); q.random = true; q.collection = { name: "Skulls", uri: "cid://cover", minted: 2, copies: 1111 }
            function claim(row) { return { ok: true, state: "landed", message: "You got it.", config: "Cfg", holding: "H", number: 3, row: row, piece: row === null ? null : "Skulls #" + (row + 1) } }
            function now(row, settled) { return { ok: true, answer: claim(row), settled: settled === true } }
            fake.replies = { mint: [q, now(958), now(null), now(48), now(48, true)], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "done", result: { answer: claim(958) } }] }
            it.watchEveryMs = 1500; it.open("r1", { version: "1", config: "Cfg" }, "skulls"); tryCompare(it, "phase", "ask"); press("Claim"); tryCompare(it, "pictureUri", "cid://cover#row=958", 9000)
            it.pictureArt = { piece: { row: 958, of: 1111, name: "Skulls #959", traits: [] } }; verify(find(it, "Download"))
            tryVerify(function() { return find(it, "The testnet replaced the block with your claim, so yours is being drawn again. It shows here by itself.") !== null }, 9000)
            compare(it.pictureUri, ""); it.pictureArt = null; wait(50); verify(findChild(it, "mintMystery")); verify(!find(it, "Download"))
            tryCompare(it, "pictureUri", "cid://cover#row=48", 9000); verify(find(it, "The testnet replaced the block with your claim, so yours was drawn again. You got Skulls #49."))
            it.pictureArt = { piece: { row: 48, of: 1111, name: "Skulls #49", traits: [] } }; verify(find(it, "The testnet replaced the block with your claim, so yours was drawn again. You got Skulls #49."))
            compare(it.mine.row, "48"); compare(JSON.parse(fake.calls.filter(function(c) { return c[1] === "claimed" })[0][2]), { config: "Cfg", holding: "H" })
            tryCompare(it, "watching", false, 9000); var asked = fake.count("mint"); wait(2000); compare(fake.count("mint"), asked)
            // Another replacement, just before a press: nothing opens, and the sheet switches.
            fake.replies = { mint: [{ ok: true, answer: claim(48), rereading: true }, now(5)], share_x: [{ ok: true }], piece_save: [{ ok: true, file: "x.png" }] }
            press("Share on X"); tryVerify(function() { return find(it, "Reading the chain…") !== null }); tryCompare(it, "pictureUri", "cid://cover#row=5", 6000)
            compare(fake.count("share_x"), 0); verify(find(it, "The testnet replaced the block with your claim, so yours was drawn again. You got Skulls #6."))
            it.pictureArt = { piece: { row: 5, of: 1111, name: "Skulls #6", traits: [] } }; verify(find(it, "Your claim was drawn again, so this one is yours now. Nothing was opened or saved."))
            press("Share on X"); tryVerify(function() { return fake.count("share_x") === 1 }); compare(fake.calls.filter(function(c) { return c[0] === "share_x" })[0][1], "I got Skulls #6 of 1,111, on Logos.")
            fake.replies = { mint: [now(7)] }; press("Download"); tryCompare(it, "pictureUri", "cid://cover#row=7", 6000); compare(fake.count("piece_save"), 0)
            press("Back to Skulls"); verify(!it.watching); compare(fake.answers.length, 1); compare(fake.answers[0][1].row, 958)
        }
        // 0.12.2: the buttons are there from the start, and can't be pressed while the chain is read.
        Component { id: shareComp; PieceShare { host: fake; coreModule: "core" } }
        function test_buttons_wait_for_the_chain() {
            var share = createTemporaryObject(shareComp, stage, { waiting: "Reading the chain…" })
            verify(share.visible); verify(find(share, "Reading the chain…"))
            for (var b of ["Download", "Share on X", "Share on Somewhere"]) { var hit = find(share, b); verify(hit, b); compare(hit.enabledNow, false); mouseClick(hit) }
            compare(fake.calls.length, 0)
            share.piece = { config: "Cfg", row: "0", name: "Skulls #1", n: 1, copies: 1111, picture: true }; share.waiting = ""
            verify(find(share, "Download").enabledNow); verify(!find(share, "Reading the chain…"))
            share.piece = null; verify(!share.visible)
        }
        function test_cancel() { fake.replies = { mint: [quote(true)] }; ask(); tryCompare(it, "phase", "ask"); press("Cancel"); compare(fake.answers[0][1].state, "cancelled"); verify(!it.visible); compare(fake.count("start"), 0); compare(fake.forward, ["zombies_ui"]) }
        function test_taken() { fake.replies = { mint: [{ ok: false, message: "x", answer: reply(false, "taken", "Someone already owns these words. Change them and try again.") }] }; ask(); tryCompare(it, "phase", "ended"); compare(fake.answers[0][1].state, "taken"); verify(!find(it, "Claim")); verify(find(it, "Back to Zombies")) }
        function test_short() {
            fake.replies = { mint: [quote(false)], faucet: [{ ok: true }] }; ask(); tryCompare(it, "phase", "ask")
            press("Claim"); compare(fake.count("start"), 0)
            press("Get test LEZ"); tryVerify(function() { return find(it, "Test LEZ is on its way. Claim turns on once it arrives.") !== null })
            verify(fake.calls[1][1].indexOf("key-of-2jAr") > 0)
        }
        // 0.10.6: "Add LEZ from Names Wallet" ran off a 390 or 700 px window (288 and 600 px for the app).
        function test_nothing_sticks_out_when_short_of_lez_data() { return [{ tag: "290", w: 288 }, { tag: "600", w: 600 }, { tag: "1180", w: 1180 }] }
        function test_nothing_sticks_out_when_short_of_lez(d) {
            stage.width = d.w; fake.replies = { mint: [quote(false)] }; ask(); it.namesWallet = true; tryCompare(it, "phase", "ask"); wait(50)
            for (var words of [addLez, "Get test LEZ", "Cancel", "Claim"]) { var b = find(it, words); verify(b, words); var x = b.mapToItem(it, 0, 0).x; verify(x >= 0 && x + b.width <= d.w, words + " ends at " + (x + b.width) + " of " + d.w) }
            for (var t of ["mintShort", "mintLine"]) { var s = findChild(it, t); verify(!s.visible || s.mapToItem(it, s.width, 0).x <= d.w, t) }
        }
        // 0.10.6: every size settles. At some, the bar fitted beside the picture only while it wasn't there.
        function test_every_window_size_settles() {
            fake.replies = { mint: [quote(false)] }; ask(); it.namesWallet = true; tryCompare(it, "phase", "ask")
            for (var w = 560; w <= 1000; w += 20) for (var h = 420; h <= 860; h += 20) {
                stage.width = w; stage.height = h; wait(0)
                var bar = findChild(it, "mintBar"), was = [it.beside, bar.y, bar.height].join(); wait(0)
                compare([it.beside, bar.y, bar.height].join(), was, w + "x" + h); verify(bar.y + bar.height <= h, w + "x" + h + " ends inside")
            }
        }
        // 0.10.6: another one asked for by the same app takes the place of one nobody claimed yet.
        function test_the_one_asked_for_last_is_shown() {
            fake.replies = { mint: [quote(true)], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "running", words: "Claiming your NFT…" }] }
            ask(); tryCompare(it, "phase", "ask")
            it.open("r2", { version: "1", config: "Cfg", prompt: "Second one" }, "zombies_ui"); compare(it.request.id, "r2"); verify(!find(it, "Claim").live); tryCompare(it, "phase", "ask")
            compare(fake.answers.length, 1); compare(fake.answers[0][0], "r1"); compare(fake.answers[0][1].state, "cancelled")
            // Not by another app, and not while it is being claimed.
            it.open("r3", asked, "other_ui"); compare(it.request.id, "r2"); compare(fake.answers[1][0], "r3"); compare(fake.answers[1][1].message, "Logos Pioneers has another NFT open. Claim or cancel that one first.")
            press("Claim"); compare(it.phase, "claiming"); it.open("r4", asked, "zombies_ui"); compare(it.request.id, "r2"); compare(fake.answers[2][1].message, "Logos Pioneers is already claiming an NFT. Try again when it is done.")
        }
        // 0.10.5: LEZ that was sent isn't asked for a second time while it is on its way.
        function test_sent_lez_is_not_asked_for_twice() {
            var poor = quote(false); poor.balance = "0"
            fake.replies = { mint: [poor], faucet: [{ ok: true }] }; ask(); tryCompare(it, "phase", "ask")
            press("Get test LEZ"); tryVerify(function() { return find(it, "On its way…") !== null }); press("On its way…"); compare(fake.count("faucet"), 1)
            // Closed and asked again: still on its way.
            press("Cancel"); it.open("r2", asked, "zombies_ui"); tryCompare(it, "phase", "ask"); verify(!find(it, "Get test LEZ").live); verify(find(it, "LEZ is on its way. Claim turns on once it arrives."))
            // Never came: it can be asked for again.
            it.lezSentMs = Date.now() - 6 * 60 * 1000; it.stopWaiting(); verify(find(it, "Get test LEZ").live); verify(find(it, "The LEZ hasn't arrived yet. You can wait, or ask again."))
        }
        function test_names_payment_is_not_asked_for_twice() {
            fake.replies = { mint: [quote(false)] }; ask(); it.namesWallet = true; tryCompare(it, "phase", "ask")
            press(addLez); fake.tell("", "sent"); verify(!find(it, addLez).live); verify(!find(it, "Get test LEZ")); press("On its way…"); compare(fake.paid.length, 1)
            fake.replies = { mint: [quote(true)] }; it.check(0); tryVerify(function() { return it.quote.enough === true }); compare(it.lezSentMs, 0); compare(it.line, "")
        }
        readonly property string addLez: "Add 50,000,000 LEZ from Names Wallet"
        function test_lez_from_names() {
            fake.replies = { mint: [quote(false)] }; ask(); it.namesWallet = true; tryCompare(it, "phase", "ask")
            press(addLez); compare(fake.paid, [["2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD", "50000000"]])
            fake.tell("Waiting for you to approve the payment in Names Wallet.", "open"); verify(find(it, "Waiting for you to approve the payment in Names Wallet.")); verify(it.namesBusy)
            fake.tell("You declined the payment in Names Wallet. Nothing was sent.", "failed"); verify(!it.namesBusy); verify(find(it, "You declined the payment in Names Wallet. Nothing was sent."))
            press(addLez); compare(fake.paid.length, 2)
            fake.replies = { mint: [quote(true)] }; fake.tell("", "sent")
            tryVerify(function() { return it.quote.enough === true }); compare(it.line, ""); verify(!find(it, addLez))
            var late = fake.tell; press("Cancel"); late("late", "failed"); compare(it.line, ""); compare(fake.stopped, 0)
        }
        function test_cancel_withdraws_the_payment() { fake.replies = { mint: [quote(false)] }; ask(); it.namesWallet = true; tryCompare(it, "phase", "ask"); press(addLez); press("Cancel"); compare(fake.stopped, 1); verify(!it.visible) }
        function test_no_names_payment_to_a_new_account() {
            var q = quote(false); q.balance = "0"; fake.replies = { mint: [q] }; ask(); it.namesWallet = true; tryCompare(it, "phase", "ask"); verify(!find(it, addLez)); verify(find(it, "Get test LEZ"))
        }
        function test_failure_can_be_tried_again() {
            fake.replies = { mint: [quote(true)], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "failed", error: "The claim didn't go through. Try again.", result: { answer: reply(false, "refused", "x") } }, { ok: true, state: "done", result: { answer: reply(true, "landed", "You own Zombies #13.") } }] }
            ask(); tryCompare(it, "phase", "ask"); press("Claim"); tryVerify(function() { return find(it, "Try again") !== null }, 5000); compare(fake.answers.length, 0)
            press("Try again"); tryCompare(it, "phase", "ended", 5000); compare(fake.answers.length, 1); compare(fake.answers[0][1].ok, true)
        }
        // An earlier claim was cut off (core 0.8.3): nothing is claimed without a second yes.
        function test_a_claim_that_may_be_on_its_way_needs_a_second_yes() {
            var maybe = quote(true); maybe.maybe_sent = true
            fake.replies = { mint: [{ ok: true, already: true, state: "working", maybe_sent: true, message: "This claim may still be on its way.", answer: reply(true, "working", "This claim may still be on its way.") }, maybe], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "done", result: { answer: reply(true, "landed", "You own Zombies #13.") } }] }
            ask(); tryCompare(it, "phase", "ended"); verify(find(it, "This claim may still be on its way.")); verify(find(it, "Back to Zombies")); compare(fake.count("start"), 0)
            press("Claim again"); tryCompare(it, "phase", "ask"); compare(fake.count("start"), 0); verify(find(it, "An earlier claim of this NFT may still be on its way. Claim again only if it doesn't show up."))
            press("Claim again"); tryCompare(it, "phase", "ended", 5000); compare(fake.count("start"), 1); compare(fake.answers.length, 1); verify(find(it, "You own Zombies #13.")); verify(!find(it, "Claim again"))
            compare(fake.calls.filter(function(c) { return JSON.stringify(c).indexOf("again") >= 0 }).length, 2)
            // The next request starts afresh.
            fake.replies = { mint: [quote(true)] }; it.close(); ask(); tryCompare(it, "phase", "ask"); verify(find(it, "Claim")); verify(!find(it, "Claim again"))
        }
        // The second yes fails (the cut-off claim's helper still works): it can be tried again.
        function test_a_second_yes_that_fails_can_be_tried_again() {
            var maybe = quote(true); maybe.maybe_sent = true
            fake.replies = { mint: [{ ok: true, already: true, state: "working", maybe_sent: true, message: "m", answer: reply(true, "working", "This claim may still be on its way.") }, maybe], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "failed", error: "Wait a minute, then try again.", result: { answer: reply(false, "refused", "x") } }, { ok: true, state: "done", result: { answer: reply(true, "landed", "You own Zombies #13.") } }] }
            ask(); tryCompare(it, "phase", "ended"); press("Claim again"); tryCompare(it, "phase", "ask"); press("Claim again")
            tryVerify(function() { return find(it, "Wait a minute, then try again.") !== null && it.phase === "ask" }, 5000); press("Claim again")
            tryCompare(it, "phase", "ended", 5000); compare(fake.count("start"), 2); compare(fake.answers.length, 1); verify(find(it, "You own Zombies #13."))
        }
        // Long after that claim the core quotes at once, and still says so.
        function test_an_old_claim_is_still_told() {
            var maybe = quote(true); maybe.maybe_sent = true
            fake.replies = { mint: [maybe], start: [{ ok: false, error: "No." }] }
            ask(); tryCompare(it, "phase", "ask"); verify(find(it, "Claim again")); press("Claim again"); tryCompare(it, "phase", "ask"); verify(JSON.stringify(fake.calls.filter(function(c) { return c[0] === "start" })).indexOf("again") > 0)
        }
        function test_second_request_while_open() { fake.replies = { mint: [quote(true)] }; ask(); it.open("r2", asked, "x"); compare(fake.answers[0][0], "r2"); compare(fake.answers[0][1].ok, false); compare(it.request.id, "r1") }
        function test_no_answer_and_bad_request() {
            ask(); tryCompare(it, "phase", "ended"); compare(fake.answers[0][1].state, "refused"); press("Back to Zombies")
            it.open("r3", { version: 1, config: {}, prompt: null }, "x"); compare(fake.answers[1][0], "r3"); compare(fake.answers[1][1].ok, false)
        }
        function test_buttons_stay_put_data() { return [{ tag: "half screen", w: 763, h: 830 }, { tag: "big", w: 1520, h: 1640 }, { tag: "wide", w: 900, h: 760 }, { tag: "short", w: 1100, h: 420 }, { tag: "narrow", w: 390, h: 700 }, { tag: "phone", w: 300, h: 600 }] }
        function test_buttons_stay_put(d) {
            stage.width = d.w; stage.height = d.h
            fake.replies = { mint: [{ ok: false, retry_soon: true }, quote(false)] }; ask(); wait(100)
            var before = find(it, "Cancel").mapToItem(stage, 0, 0)
            tryCompare(it, "phase", "ask", 9000); wait(100)
            var after = find(it, "Cancel").mapToItem(stage, 0, 0)
            compare(after.x, before.x); compare(Math.round(after.y), Math.round(before.y))
        }
        // Beside the picture, never below its lower edge.
        function test_buttons_beside_the_picture_data() { return [{ tag: "half screen", w: 763, h: 830 }, { tag: "big", w: 1520, h: 1640 }, { tag: "wide", w: 900, h: 760 }] }
        function test_buttons_beside_the_picture(d) {
            stage.width = d.w; stage.height = d.h
            fake.replies = { mint: [quote(true)], start: [{ ok: true, job_id: "j" }], job: [{ ok: true, state: "running", words: "Claiming your NFT…" }] }
            it.open("r1", { version: "1", config: "8BarYWtk4qp7bnenJspmy6vKbXTeNaf5PFpRuFQArvx8", prompt: "logos is private" }, "zombies_ui"); tryCompare(it, "phase", "ask"); wait(100)
            var pic = findChild(it, "mintPicture"), hit = find(it, "Claim"), at = hit.mapToItem(stage, 0, 0), from = pic.mapToItem(stage, 0, 0)
            verify(it.beside); verify(at.x >= from.x + pic.width); verify(at.y + hit.height <= from.y + pic.height + 40, at.y + " " + from.y)
            grabImage(stage).save("mint-" + d.w + ".png")
            press("Claim"); tryCompare(it, "line", "Claiming your NFT…", 5000); wait(50)
            compare(hit.mapToItem(stage, 0, 0).y, at.y); grabImage(stage).save("mint-" + d.w + "-claiming.png")
        }
        function outside(item, list) {
            if (!item.visible) return list
            var x = item.mapToItem(stage, 0, 0).x
            if (item.text !== undefined && item.text !== "" && (x < 0 || x + item.width > stage.width + 0.5 || item.contentWidth > item.width + 1)) list.push(item.text)
            for (var i = 0; i < item.children.length; i++) outside(item.children[i], list)
            return list
        }
        function test_nothing_cut_off_data() { return [{ tag: "390", w: 390 }, { tag: "300", w: 300 }, { tag: "700", w: 700 }] }
        function test_nothing_cut_off(d) {
            stage.width = d.w; fake.replies = { mint: [quote(false)] }
            it.open("r1", { version: "1", config: "8BarYWtk4qp7bnenJspmy6vKbXTeNaf5PFpRuFQArvx8", prompt: "green eyes black glasses red scarf gold crown and a very long mohawk in pink with blood on it, smoking, one arm, big hat" }, "zombies_ui")
            tryCompare(it, "phase", "ask"); wait(100); compare(outside(it, []), [])
            verify(it.pictureUri.indexOf("draw://zombies_core/green") === 0)
            grabImage(stage).save("mint-" + d.w + ".png")
        }
        function test_unknown_app() { fake.replies = { mint: [quote(true)] }; it.open("r1", asked, ""); compare(it.pictureUri, ""); tryCompare(it, "phase", "ask"); press("Cancel"); compare(fake.forward, []) }
        function test_picture() { fake.replies = { mint: [quote(Qt.application.arguments.indexOf("short") < 0)] }; ask(); tryCompare(it, "phase", "ask"); wait(100); grabImage(stage).save("mint-sheet.png") }
    }
}
