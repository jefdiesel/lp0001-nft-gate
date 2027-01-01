// Every page at every window width: it settles, and no words stick out of the page (0.10.6).
// qmltestrunner -import … -input tests/tst_widths.qml
import QtQuick
import QtTest

Item {
    id: w
    width: 1180; height: 760
    Loader { id: ld; anchors.fill: parent }
    TestCase {
        name: "Widths"; when: windowShown
        function out(it, list) {
            if (!it.visible) return list
            if (it.paintedWidth !== undefined && it.color !== undefined && String(it.text) !== "") {
                var x = it.mapToItem(w, 0, 0).x
                if (x < 0 || x + Math.min(it.paintedWidth, it.width) > w.width + 1) list.push(String(it.text).slice(0, 40) + " ends at " + Math.round(x + it.width))
            }
            for (var i = 0; i < it.children.length; i++) out(it.children[i], list)
            return list
        }
        function test_pages_data() { return ["empty", "claimed", "entered", "room_full", "collections-list-3", "add-form", "add-resume", "copies-grid-rows", "copy-view-finisher", "collection-view-completion", "collection-view-percopy", "copies-random", "copy-view-random", "copy-view-drawing", "copy-send", "copy-send-refused", "copy-send-confirm", "copy-sent", "portraits-big", "sheet-ask-short", "sheet-done", "finisher-sheet-short", "finisher-stopped"].map(function(m) { return { tag: m } }) }
        function test_pages(d) {
            w.width = 1180; ld.setSource("../qml/Main.qml", { stubMode: d.tag }); wait(1500)
            for (var i = 288; i <= 1180; i += i < 700 ? 13 : 60) { w.width = i; wait(20); compare(out(ld.item, []).join(" | "), "", "at " + i) }
        }
    }
}
