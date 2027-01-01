// SPDX-License-Identifier: MIT OR Apache-2.0
// A claimed piece's buttons (0.12.1): Download, Share on X, Share on Somewhere, and how the last
// press went. The core makes the picture, writes the file and opens the browser. `host` makes the
// calls (callModule, parseJson) and asks Somewhere (askSomewhere). Nothing is posted from here.
import QtQuick
import QtQuick.Layouts
import "kit"
import "collections_ui.mjs" as ColUi
import "share_ui.mjs" as ShareUi

ColumnLayout {
    id: share
    property Look look: Look {}
    property var host: null
    property string coreModule: ""
    // share_ui's shareOf, or null: nothing shows.
    property var piece: null
    // Why the buttons can't be pressed yet (0.12.2), or "": they show from the start then.
    property string waiting: ""
    // The chain says that this piece is nobody's: what is shown is out of date.
    signal outdated()
    readonly property string key: piece ? piece.config + "/" + piece.row : ""
    // The button at work ("save", "x", "somewhere"), or "".
    property string busy: ""
    property string note: ""
    property string tone: ""
    // Counts presses, so an answer for another piece or an older press is dropped.
    property int asked: 0

    objectName: "pieceShare"
    visible: piece !== null || waiting !== ""
    spacing: 10
    // A press found that the claim is another piece now: said again on the new one.
    property bool moved: false
    onKeyChanged: {
        asked += 1
        busy = ""
        tone = ""
        note = moved && piece !== null ? ShareUi.MOVED : ""
        if (piece !== null) moved = false
    }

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
    Timer { id: readAgain; property var run: null; interval: ShareUi.READ_AGAIN_MS; onTriggered: run() }
    function call(press, method, args, then, tries) {
        var n = tries || 0
        var sent = host.callModule(coreModule, method, args, function(raw) {
            if (press !== share.asked) return
            var res = share.host.parseJson(raw)
            var reads = !!res && (res.state === "reading" || res.rereading === true || res.draw === "reading")
            if (res && res.ok === true && !reads) then(res)
            else if (reads && n < ShareUi.READ_TRIES) {
                share.note = ColUi.READING_LINE
                readAgain.run = function() { if (press === share.asked) share.call(press, method, args, then, n + 1) }
                readAgain.restart()
            }
            else if (reads) share.done(press, ShareUi.NOT_READ, "bad")
            else if (res && res.state === "unclaimed") { share.done(press, ShareUi.CHANGED, ""); share.outdated() }
            else share.done(press, ShareUi.coreWords(res), "bad")
        }, 60000)
        if (sent === false) done(press, ShareUi.NO_ANSWER, "bad")
    }
    // A random collection's piece is checked by its claim before anything is saved or opened
    // (0.12.2): its block may have been replaced since the page showed it.
    function still(press, then) {
        if (!piece.holding) { then(); return }
        note = ShareUi.CHECKING
        call(press, "mint", ["claimed", JSON.stringify({ config: piece.config, holding: piece.holding })], function(res) {
            share.note = ""
            if (res.answer && String(res.answer.row) === share.piece.row) { then(); return }
            share.moved = true
            share.done(press, ShareUi.CHANGED, "")
            share.outdated()
        })
    }
    function text() { return ShareUi.shareText(piece.name, piece.n, piece.copies, piece.config) }

    function save() {
        var press = begin("save")
        still(press, function() {
            share.call(press, "piece_save", [share.piece.config, share.piece.row], function(res) {
                share.done(press, "Saved in your Downloads folder as " + String(res.file || "") + ".", "good")
            })
        })
    }
    function shareX() {
        var press = begin("x")
        still(press, function() {
            share.call(press, "share_x", [share.text()], function() { share.done(press, ShareUi.OPENED_X, "good") })
        })
    }
    function shareSomewhere() {
        var press = begin("somewhere")
        var words = text()
        still(press, function() {
            share.call(press, "piece_png", [share.piece.config, share.piece.row], function(res) {
                var parts = ShareUi.pictureParts(res.png)
                if (parts === null) { share.done(press, ShareUi.TOO_BIG, "bad"); return }
                share.host.askSomewhere({ version: "1", text: words, picture: parts }, function(reply) {
                    var said = ShareUi.somewhereWords(reply)
                    share.done(press, said.words, said.tone)
                })
            })
        })
    }

    Flow {
        Layout.fillWidth: true
        spacing: 10
        Action {
            look: share.look
            visible: share.waiting !== "" || (share.piece !== null && share.piece.picture === true)
            label: "Download"
            busyLabel: ShareUi.SAVING
            working: share.busy === "save"
            enabledNow: share.busy === "" && share.piece !== null && share.waiting === ""
            onPressed: share.save()
        }
        Action {
            look: share.look
            label: "Share on X"
            busyLabel: ShareUi.OPENING
            working: share.busy === "x"
            enabledNow: share.busy === "" && share.piece !== null && share.waiting === ""
            onPressed: share.shareX()
        }
        Action {
            look: share.look
            visible: share.waiting !== "" || (share.piece !== null && share.piece.picture === true)
            label: "Share on Somewhere"
            busyLabel: ShareUi.OPENING
            working: share.busy === "somewhere"
            enabledNow: share.busy === "" && share.piece !== null && share.waiting === ""
            onPressed: share.shareSomewhere()
        }
    }
    Text {
        objectName: "pieceShareNote"
        textFormat: Text.PlainText
        visible: text !== ""
        Layout.fillWidth: true
        text: share.waiting !== "" ? share.waiting : share.note
        color: share.tone === "good" ? share.look.good : share.tone === "bad" ? share.look.brass : share.look.dim
        font.family: share.look.sans
        font.pixelSize: share.look.px(14)
        wrapMode: Text.Wrap
    }
}
