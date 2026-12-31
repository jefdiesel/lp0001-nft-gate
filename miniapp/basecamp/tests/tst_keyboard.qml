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
        function test_a_card_opens_with_return() {
            stops("copies-grid"); var win = ld.item.Window.window
            for (var i = 0; i < 20 && !/ #\d/.test(win.activeFocusItem.Accessible.name); i++) { keyClick(Qt.Key_Tab); wait(15) }
            keyClick(Qt.Key_Return); tryVerify(function() { return ld.item.copyViewHolding !== "" })
        }
    }
}
