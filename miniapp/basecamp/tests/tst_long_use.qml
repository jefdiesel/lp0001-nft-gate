// Long use of the page's own picture and name look-ups, with a bridge that answers at once.
// Qt 6.9.2 (Basecamp's) dies in QV4::Object::insertMember when keys are added to and deleted from one
// plain object again and again (Logos problem 127), so nothing here may do that (0.10.9).
// qmltestrunner -import … -input tests/tst_long_use.qml
import QtQuick
import QtTest

Item {
    id: w
    width: 1180; height: 760
    Loader { id: ld; anchors.fill: parent }
    QtObject {
        id: instant
        property int calls: 0
        function callModuleAsync(mod, method, args, cb, ms) { calls++; if (cb) cb('{"ok":false,"error":"no picture"}') }
    }
    TestCase {
        name: "LongUse"; when: windowShown
        function idOf(n) { var h = (n * 2654435761 % 4294967296).toString(16); while (h.length < 8) h = "0" + h; return h + h + h + h }
        function page() { ld.setSource("../qml/Main.qml", { stubMode: "copies-grid" }); wait(1800); ld.item.activeBridge = instant; instant.calls = 0; return ld.item }
        function test_lookups_data() { return [{ tag: "thumbs", f: "ensureCidThumb", at: "cid://" }, { tag: "drawn", f: "ensureDrawn", at: "draw://zombies_core/" }, { tag: "big", f: "ensureCidBig", at: "cid://" }] }
        function test_lookups(d) {
            var m = page()
            for (var i = 0; i < 20000; i++) m[d.f](d.at + idOf(i % 500))
            verify(instant.calls >= 20000, "every look-up asks again after a failed one: " + instant.calls)
        }
        // Answers arrive out of order, a few on their way at any time, as with a real module.
        function test_overlapping_lookups() {
            var m = page(), waiting = [], seed = 7
            m.activeBridge = { callModuleAsync: function(mod, method, args, cb, ms) { waiting.push(cb) } }
            function rnd(n) { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n }
            for (var i = 0; i < 60000; i++) {
                if (waiting.length < 3 && rnd(3) > 0) m.ensureCidThumb("cid://" + idOf(rnd(500)))
                else if (waiting.length) waiting.splice(rnd(waiting.length), 1)[0]('{"ok":false}')
            }
        }
        function canvases(it, out) {
            if (it.paints !== undefined && it.visible) out.push(it)
            for (var i = 0; i < it.children.length; i++) canvases(it.children[i], out)
            return out
        }
        // One more picture for the page paints that picture, not every card again (0.10.9).
        function test_a_new_picture_paints_no_other_card() {
            var m = page(); wait(500); var cards = canvases(m, [])
            verify(cards.length > 3, "cards on the page: " + cards.length)
            var before = cards.map(function(c) { return c.paints }).join();
            for (var i = 0; i < 5; i++) { m.recordCidArt("cid://other" + i, { width: 1, height: 1, rgba_b64: "AAAAAA==" }); wait(60) }
            verify(m.cidArtCache["cid://other4"]); compare(cards.map(function(c) { return c.paints }).join(), before)
        }
    }
}
