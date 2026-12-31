// Tab through the pages: every stop has a name or is a box, and is on screen when it has the focus.
// qmltestrunner -import … -input tests/tst_keyboard.qml
import QtQuick
import QtTest

Item {
    id: w
    width: 1180; height: 760
    Loader { id: ld; anchors.fill: parent }
    TestCase {
        name: "Keyboard"; when: windowShown
        function stops(mode) {
            ld.setSource("../qml/Main.qml", { stubMode: mode }); wait(1800)
            var seen = [], win = ld.item.Window.window
            for (var i = 0; i < 60; i++) {
                keyClick(Qt.Key_Tab); wait(15)
                var f = win.activeFocusItem, name = f.Accessible && f.Accessible.name ? f.Accessible.name : ""
                if (name === "Your Pioneer" && seen.indexOf(name) >= 0) break
                verify(name !== "" || f.cursorPosition !== undefined, mode + ": a stop without a name after " + seen.join(" | "))
                var y = f.mapToItem(w, 0, 0).y
                verify(y >= 0 && y + f.height <= w.height, mode + ": " + name + " has the focus and isn't on screen")
                seen.push(name || "box")
            }
            return seen
        }
        function test_pages_data() { return ["empty", "claimed", "entered", "collections-list-3", "add-form", "copies-grid", "copy-view", "collection-view-percopy", "portraits-big", "finisher-sheet"].map(function(m) { return { tag: m } }) }
        function test_pages(d) { verify(stops(d.tag).length > 3) }
        function byText(it, t) {
            if (it.visible && it.text === t) return it
            for (var i = 0; i < it.children.length; i++) { var f = byText(it.children[i], t); if (f) return f }
            return null
        }
        function shows(it, re) {
            if (it.visible && it.text !== undefined && re.test(String(it.text))) return true
            for (var i = 0; i < it.children.length; i++) if (shows(it.children[i], re)) return true
            return false
        }
        // Step 1 names the account as everywhere else; the faucet still gets its initial key (0.10.8).
        function test_step_one_shows_an_address_not_a_key() {
            ld.setSource("../qml/Main.qml", { stubMode: "empty" }); wait(1800); var m = ld.item
            compare(m.faucetFieldAddress, m.builtinPublicInitialKey); verify(m.faucetFieldAddress.length >= 64)
            verify(shows(m, /^It goes to your Logos Pioneers account /)); verify(!shows(m, /[0-9a-f]{64}/), "no key on the page")
            byText(m, "Another account").pressed(); wait(3000)
            compare(m.faucetFieldAddress, "", "an empty box, and it stays empty"); verify(!byText(m, "Another account"))
            m.faucetFieldAddress = "someone else's"; m.refreshCoreStatus(null); wait(1500)
            compare(m.faucetFieldAddress, "someone else's", "a refresh never puts the wallet's own account back")
            m.markFaucetClaimed("someone else's", "25000000"); wait(300)
            compare(m.stepFaucet.state, "now", "their LEZ is not this wallet's step 1"); verify(m.faucetClaimedNow && !m.ownFaucetClaimed)
            byText(m, "Back to my own account").pressed(); compare(m.faucetFieldAddress, m.builtinPublicInitialKey)
            verify(byText(m, "Another account"))
        }
        function test_a_card_opens_with_return() {
            stops("copies-grid"); var win = ld.item.Window.window
            for (var i = 0; i < 20 && !/ #\d/.test(win.activeFocusItem.Accessible.name); i++) { keyClick(Qt.Key_Tab); wait(15) }
            keyClick(Qt.Key_Return); tryVerify(function() { return ld.item.copyViewHolding !== "" })
        }
    }
}
