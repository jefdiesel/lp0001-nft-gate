// SPDX-License-Identifier: MIT OR Apache-2.0
// A claimed piece's buttons (0.12.1): Download, Share on X, Share on Somewhere, and how the last
// press went. The core makes the picture, writes the file and opens the browser. `host` makes the
// calls (callModule, parseJson) and asks Somewhere (askSomewhere). Nothing is posted from here.
import QtQuick
import QtQuick.Layouts
import "kit"
import "share_ui.mjs" as ShareUi

ColumnLayout {
    id: share
    property Look look: Look {}
    property var host: null
    property string coreModule: ""
    // share_ui's shareOf, or null: nothing shows.
    property var piece: null
    readonly property string key: piece ? piece.config + "/" + piece.row + "/" + piece.name : ""
    // The button at work ("save", "x", "somewhere"), or "".
    property string busy: ""
    property string note: ""
    property string tone: ""
    // Counts presses, so an answer for another piece or an older press is dropped.
    property int asked: 0

    objectName: "pieceShare"
    visible: piece !== null
    spacing: 10
    onKeyChanged: { asked += 1; busy = ""; note = ""; tone = "" }

    function begin(what) {
        busy = what
        note = ""
        tone = ""
        return ++asked
    }
    function done(press, words, how) {
        if (press !== asked) return
        busy = ""
        note = words
        tone = how
    }
    function call(press, method, args, then) {
        var sent = host.callModule(coreModule, method, args, function(raw) {
            if (press !== share.asked) return
            var res = share.host.parseJson(raw)
            if (res && res.ok === true) then(res)
            else share.done(press, ShareUi.coreWords(res), "bad")
        }, 60000)
        if (sent === false) done(press, ShareUi.NO_ANSWER, "bad")
    }
    function text() { return ShareUi.shareText(piece.name, piece.n, piece.copies, piece.config) }

    function save() {
        var press = begin("save")
        call(press, "piece_save", [piece.config, piece.row], function(res) {
            share.done(press, "Saved in your Downloads folder as " + String(res.file || "") + ".", "good")
        })
    }
    function shareX() {
        var press = begin("x")
        call(press, "share_x", [text()], function() { share.done(press, ShareUi.OPENED_X, "good") })
    }
    function shareSomewhere() {
        var press = begin("somewhere")
        var words = text()
        call(press, "piece_png", [piece.config, piece.row], function(res) {
            var parts = ShareUi.pictureParts(res.png)
            if (parts === null) { share.done(press, ShareUi.TOO_BIG, "bad"); return }
            share.host.askSomewhere({ version: "1", text: words, picture: parts }, function(reply) {
                var said = ShareUi.somewhereWords(reply)
                share.done(press, said.words, said.tone)
            })
        })
    }

    Flow {
        Layout.fillWidth: true
        spacing: 10
        Action {
            look: share.look
            visible: share.piece !== null && share.piece.picture === true
            label: "Download"
            busyLabel: ShareUi.SAVING
            working: share.busy === "save"
            enabledNow: share.busy === ""
            onPressed: share.save()
        }
        Action {
            look: share.look
            label: "Share on X"
            busyLabel: ShareUi.OPENING
            working: share.busy === "x"
            enabledNow: share.busy === ""
            onPressed: share.shareX()
        }
        Action {
            look: share.look
            visible: share.piece !== null && share.piece.picture === true
            label: "Share on Somewhere"
            busyLabel: ShareUi.OPENING
            working: share.busy === "somewhere"
            enabledNow: share.busy === ""
            onPressed: share.shareSomewhere()
        }
    }
    Text {
        objectName: "pieceShareNote"
        textFormat: Text.PlainText
        visible: text !== ""
        Layout.fillWidth: true
        text: share.note
        color: share.tone === "good" ? share.look.good : share.tone === "bad" ? share.look.brass : share.look.dim
        font.family: share.look.sans
        font.pixelSize: share.look.px(14)
        wrapMode: Text.Wrap
    }
}
