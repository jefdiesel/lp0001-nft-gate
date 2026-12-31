// The Send card with real presses: qmltestrunner -import … -input tests/tst_send_card.qml
import QtQuick
import QtTest
import "../qml"

Item {
    id: stage
    width: 700; height: 900
    QtObject {
        id: fake
        property var calls: []
        property var replies: ({})
        property var copied: []
        property var lost: null
        function parseJson(raw) { try { return JSON.parse(raw) } catch (e) { return null } }
        function copyToClipboard(text, which) { copied = copied.concat([[text, which]]) }
        function findLostStart(op, config, found, none) { lost = { op: op, found: found, none: none } }
        function callModule(module, method, args, done) {
            for (var a of args) if (typeof a !== "string") throw new Error("not text: " + a)
            calls = calls.concat([[method].concat(args)])
            var key = method === "nft_send" && JSON.parse(args[1]).to === "" ? "link" : method
            var list = replies[key] || []
            var r = list.length > 1 ? list.shift() : list[0]
            Qt.callLater(function() { done(r === undefined ? "" : JSON.stringify(r)) })
            return true
        }
        function count(method) { return calls.filter(function(c) { return c[0] === method }).length }
    }
    Component { id: comp; SendCard { width: stage.width; host: fake; coreModule: "core" } }
    SignalSpy { id: moved; signalName: "moved" }
    TestCase {
        name: "SendCard"; when: windowShown
        property var it
        readonly property string to: "AxZMcyHoFGtgzJg4a3PMR27XcNminaMe8iPWr6NT5wa9"
        readonly property var held: ({ name: "Orbit", copy_number: 3, holding: "MyHolding" })
        function quote(enough) { return { ok: true, name: "Orbit", copy_number: 3, holding: "MyHolding", to: to, balance: enough ? "9000000" : "5", enough: enough, total: "458400", likely: "218400", earlier: false } }
        function init() {
            fake.calls = []; fake.copied = []; fake.lost = null; fake.replies = { link: [{ ok: true, link: "nft:P/D" }] }
            it = createTemporaryObject(comp, stage); moved.target = it; moved.clear(); verify(!it.visible)
            it.open(held, false); verify(it.visible); tryCompare(it, "link", "nft:P/D")
        }
        function find(item, words) {
            if (!item.visible) return null
            if (item.label === words && item.pressed || item.text === words) return item
            for (var i = 0; i < item.children.length; i++) { var hit = find(item.children[i], words); if (hit) return hit }
            return null
        }
        function press(words) { var hit = find(it, words); verify(hit, words + " shows"); wait(30); mouseClick(hit) }
        function field() { return findChild(it, "sendAccount") }
        function toConfirm() { field().text = " Public/" + to; press("Check account"); tryCompare(it, "phase", "confirm") }

        function test_sends_once_to_the_account_that_was_shown() {
            fake.replies.nft_send = [quote(true)]; fake.replies.start = [{ ok: true, job_id: "j" }]
            fake.replies.job = [{ ok: true, state: "running", words: "Sending your NFT…" }, { ok: true, state: "done", words: "Sent. Orbit #3 is in its new account." }]
            press("Copy link"); compare(fake.copied[0][0], "nft:P/D")
            toConfirm(); verify(find(it, "Public/" + to)); compare(fake.count("start"), 0)
            // What the field says now changes nothing.
            field().text = "Public/Other"
            press("Send NFT"); compare(it.phase, "sending"); verify(!find(it, "Cancel")); it.close(); verify(it.visible)
            var b = find(it, "Send NFT"); if (b) mouseClick(b)
            tryCompare(it, "phase", "ended", 9000); verify(find(it, "Sent. Orbit #3 is in its new account."))
            compare(fake.count("start"), 1); compare(JSON.parse(fake.calls.filter(function(c) { return c[0] === "start" })[0][2]), { holding: "MyHolding", to: "Public/" + to })
            compare(moved.count, 1); compare(moved.signalArguments[0][0], "MyHolding"); compare(moved.signalArguments[0][1], true); press("Close"); verify(!it.visible)
        }
        function test_refused_says_why_and_what_next() {
            fake.replies.nft_send = [{ ok: false, code: "not_ready", message: "That account isn't ready for this collection yet." }, quote(true)]
            press("Check account"); verify(find(it, "Paste the account the other person sent you.")); compare(fake.count("nft_send"), 1)
            field().text = "Public/" + to; press("Check account"); tryCompare(it, "tone", "bad"); compare(it.phase, "paste")
            verify(find(it, "That account isn't ready for this collection yet.")); verify(it.next !== "")
            press("Check account"); tryCompare(it, "phase", "confirm"); compare(it.next, ""); press("Back"); compare(it.phase, "paste"); compare(fake.count("start"), 0)
        }
        function test_the_link_is_there_at_once() {
            it.close(); it.nftProgram = "P"; it.open({ name: "Orbit", copy_number: 3, holding: "MyHolding", definition: "Def" }, false); compare(it.link, "nft:P/Def")
        }
        function test_short_of_the_fee() {
            fake.replies.nft_send = [quote(false), quote(true)]; toConfirm(); verify(!find(it, "Send NFT")); it.send(); compare(fake.count("start"), 0)
            press("Check again"); tryVerify(function() { return find(it, "Send NFT") !== null })
        }
        function test_not_seen_yet_goes_on_until_the_chain_answers() {
            fake.replies.nft_send = [quote(true)]; fake.replies.start = [{ ok: true, job_id: "j" }]
            fake.replies.job = [{ ok: true, state: "not_seen_yet", words: "Sent, and not in a block yet." }, { ok: true, state: "done", words: "Sent." }]
            toConfirm(); press("Send NFT"); tryCompare(it, "phase", "waiting", 9000); compare(moved.count, 1); verify(!find(it, "Send NFT"))
            tryCompare(it, "phase", "ended", 9000); compare(it.tone, "good"); compare(moved.count, 2); compare(moved.signalArguments[0][1], false)
        }
        function test_a_lost_start_is_looked_up_never_repeated() {
            fake.replies.nft_send = [quote(true), { ok: false, code: "gone", message: "This NFT has left your wallet already." }]
            toConfirm(); press("Send NFT"); tryVerify(function() { return fake.lost !== null }); compare(fake.lost.op, "nft_send"); compare(it.phase, "sending")
            fake.lost.none(); tryCompare(it, "phase", "paste"); verify(find(it, "This NFT has left your wallet already.")); compare(fake.count("start"), 1)
        }
        function test_a_failed_send_and_a_refused_start() {
            fake.replies.nft_send = [quote(true)]; fake.replies.start = [{ ok: false, error: "Logos Pioneers is already sending an NFT. Try again when it is done." }]
            toConfirm(); press("Send NFT"); tryCompare(it, "phase", "ended"); compare(it.tone, "bad"); compare(fake.lost, null)
        }
        function test_no_words_leave_a_narrow_card() {
            fake.replies.nft_send = [quote(true)]
            stage.width = 258; wait(50)
            function out(i, list) { if (!i.visible) return list; if (i.paintedWidth !== undefined && i.mapToItem(it, 0, 0).x + i.paintedWidth > it.width) list.push(String(i.text)); for (var k = 0; k < i.children.length; k++) out(i.children[k], list); return list }
            compare(out(it, []).filter(function(t) { return t !== field().text }).join("|"), ""); toConfirm(); wait(50); compare(out(it, []).join("|"), ""); stage.width = 700
        }
    }
}
