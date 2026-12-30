// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (0.10.0): the one sheet for an NFT another app asks to claim from a prompt
// (`lez.nft.mint`). It holds its own state. `host` makes the calls (callModule, parseJson), sends
// the answer (respondTo; Basecamp takes one answer a request) and brings the asking app forward
// again (bringForward). 0.10.2: it fills the window, so nothing else of Logos Pioneers shows
// meanwhile; the facts scroll, and the buttons stay in one place at the bottom.

import QtQuick
import QtQuick.Layouts
import "kit"
import "mint_ui.mjs" as MintUi

Rectangle {
    id: sheet
    property Look look: Look {}
    property var host: null
    property string coreModule: ""
    property string faucetUrl: ""

    // {id, params, requester, received} of the request shown, or null.
    property var request: null
    // "checking", "ask", "claiming" or "ended"; "" when nothing shows.
    property string phase: ""
    property var quote: null
    property string line: ""
    // "", "good", "pending" or "bad": the colour of `line`.
    property string tone: ""
    property bool answered: false
    property string jobId: ""
    property bool faucetBusy: false
    readonly property var model: MintUi.sheet(quote)
    readonly property bool busy: request !== null && phase !== "ended"
    readonly property string appName: request ? MintUi.appLabel(request.requester) : ""
    // The picture of what is claimed, drawn from the prompt; "" when no module draws it.
    readonly property string pictureUri: request ? MintUi.pictureUri(request.params) : ""
    // Draws `pictureUri` at `side` pixels (Main's own picture box).
    property Component picture: null
    readonly property bool narrow: width < 560
    readonly property int edge: narrow ? 16 : look.edge
    readonly property real column: Math.max(0, Math.min(look.pageWidth, width - edge * 2))

    signal landed()
    // LEZ may have been spent: the page reads its balances again.
    signal paid()

    objectName: "mintRequestSheet"
    visible: request !== null
    color: look.slate
    Accessible.role: Accessible.Dialog
    Accessible.name: title.text

    function open(requestId, params, requester) {
        var p = MintUi.plain(params)
        if (busy) {
            host.respondTo(requestId, MintUi.answer(false, "refused", MintUi.BUSY, p))
            return
        }
        request = { id: requestId, params: p, requester: String(requester || ""), received: Date.now() }
        quote = null
        jobId = ""
        answered = false
        faucetBusy = false
        page.contentY = 0
        if (p.version !== "1") { end(MintUi.answer(false, "refused", MintUi.UPDATE, p)); return }
        check(0)
    }

    // Answers once. The sheet stays with how it ended.
    function respond(data) {
        if (answered || !request) return
        answered = true
        host.respondTo(request.id, data)
    }

    function end(data) {
        phase = "ended"
        line = String(data.message || "")
        tone = data.state === "landed" ? "good" : (data.ok === true ? "pending" : "bad")
        respond(data)
        if (data.state === "landed") landed()
        if (quote) paid()
    }

    // Cancel, or done: answers, then takes the person back to the app they came from (Basecamp
    // leaves them here: this intent is a hand-off).
    function close() {
        if (phase === "claiming" || !request) return
        var from = request.requester
        respond(MintUi.answer(false, "cancelled", MintUi.CANCELLED, request.params))
        request = null
        phase = ""
        line = ""
        if (from !== "") host.bringForward(from)
    }

    // `tries`: just after Logos Pioneers opens, its helper may still be being set up.
    function check(tries) {
        var asked = request.id
        if (!quote) { phase = "checking"; line = MintUi.CHECKING; tone = "pending" }
        host.callModule(coreModule, "mint", ["quote", JSON.stringify(request.params)], function(raw) {
            if (!sheet.request || sheet.request.id !== asked || sheet.phase === "claiming" || sheet.phase === "ended") return
            var res = host.parseJson(raw)
            if (res && res.retry_soon === true && tries < 6) { again.tries = tries + 1; again.restart(); return }
            if (res && res.ok === true && !res.already) {
                if (!sheet.quote) { sheet.line = ""; sheet.tone = "" }
                // The faucet's LEZ arrived.
                else if (sheet.quote.enough !== true && res.enough === true) { sheet.line = ""; sheet.tone = ""; sheet.paid() }
                sheet.quote = res
                sheet.phase = "ask"
                return
            }
            if (res && res.answer) { sheet.end(res.answer); return }
            if (!sheet.quote) sheet.end(MintUi.answer(false, "refused", MintUi.NO_CORE, sheet.request.params))
        }, 45000)
    }

    function claim() {
        if (phase !== "ask" || !quote || quote.enough !== true) return
        phase = "claiming"
        line = MintUi.STARTING
        tone = "pending"
        startJob(false)
    }

    function startJob(second) {
        host.callModule(coreModule, "start", ["prompt_claim", JSON.stringify(request.params)], function(raw) {
            var res = host.parseJson(raw)
            if (res && res.ok === true && res.job_id) { sheet.jobId = String(res.job_id); return }
            // No answer: it may have started. Asked again, the core joins the claim that runs.
            if (!(res && res.ok === false) && !second) { sheet.startJob(true); return }
            sheet.failed(String((res && res.error) || MintUi.NO_CORE), null)
        }, 20000)
    }

    // A claim that didn't go through stays open for another try, unless the words are gone.
    function failed(words, data) {
        jobId = ""
        if (answered || (data && data.state === "taken")) {
            end(data || MintUi.answer(false, "refused", words, request.params))
            return
        }
        phase = "ask"
        line = words
        tone = "bad"
        check(0)
    }

    function poll() {
        var asked = jobId
        host.callModule(coreModule, "job", [asked], function(raw) {
            var job = host.parseJson(raw)
            if (!job || job.ok !== true || asked !== sheet.jobId) return
            var data = job.result ? job.result.answer : null
            if (job.state === "done" && data) { sheet.jobId = ""; sheet.end(data) }
            else if (job.state === "failed") sheet.failed(String(job.error || job.words || ""), data)
            else sheet.line = String(job.words || sheet.line)
        }, 15000)
    }

    function askFaucet() {
        faucetBusy = true
        line = "Asking the faucet…"
        tone = "pending"
        var ask = { url: faucetUrl }
        var account = host.mintFaucetAccount(quote.account)
        if (account !== "") ask.account = account
        host.callModule(coreModule, "faucet", [JSON.stringify(ask)], function(raw) {
            sheet.faucetBusy = false
            if (sheet.phase !== "ask") return
            var res = host.parseJson(raw)
            var ok = !!res && res.ok === true
            sheet.line = ok ? MintUi.FAUCET_SENT : String((res && (res.error || res.message)) || "The faucet didn't answer. Try again in a minute.")
            sheet.tone = ok ? "pending" : "bad"
        }, 25000)
    }

    Timer { id: again; property int tries: 0; interval: 5000; onTriggered: if (sheet.request && sheet.phase === "checking") sheet.check(tries) }
    Timer { interval: 2000; repeat: true; running: sheet.jobId !== ""; onTriggered: sheet.poll() }
    Timer { interval: MintUi.CHECK_AGAIN_MS; repeat: true; running: sheet.phase === "ask" && sheet.quote !== null && sheet.quote.enough !== true; onTriggered: sheet.check(0) }
    Timer {
        interval: 5000
        repeat: true
        running: sheet.request !== null && !sheet.answered
        onTriggered: {
            if (Date.now() - sheet.request.received < MintUi.ANSWER_BY_MS) return
            if (sheet.phase === "claiming") sheet.respond(MintUi.answer(true, "working", MintUi.WORKING, sheet.request.params))
            else sheet.end(MintUi.answer(false, "cancelled", "Logos Pioneers waited 9 minutes for you to press Claim, so nothing was claimed.", sheet.request.params))
        }
    }

    // Keeps presses and the wheel from the page underneath.
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onWheel: function(wheel) { wheel.accepted = true } }

    Flickable {
        id: page
        objectName: "mintPage"
        anchors { left: parent.left; right: parent.right; top: parent.top; bottom: bar.top }
        contentWidth: width
        contentHeight: col.implicitHeight + sheet.edge * 2
        boundsBehavior: Flickable.StopAtBounds
        clip: true

        ColumnLayout {
            id: col
            x: sheet.edge
            y: sheet.edge
            width: sheet.column
            spacing: 14

            Text {
                id: title
                textFormat: Text.PlainText
                Layout.fillWidth: true
                text: MintUi.title(sheet.model, sheet.phase, sheet.appName)
                color: look.ink
                font.family: look.sans
                font.pixelSize: look.px(sheet.narrow ? 22 : 28)
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }

            GridLayout {
                Layout.fillWidth: true
                columns: sheet.narrow ? 1 : 2
                columnSpacing: 20
                rowSpacing: 14

                Loader {
                    id: pictureBox
                    objectName: "mintPicture"
                    // Whole steps of an 80-square drawing.
                    readonly property real side: sheet.narrow ? 160 : 240
                    active: sheet.pictureUri !== "" && sheet.picture !== null
                    visible: active
                    sourceComponent: sheet.picture
                    Layout.preferredWidth: side
                    Layout.preferredHeight: side
                    Layout.alignment: Qt.AlignTop | Qt.AlignLeft
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignTop
                    spacing: 12

                    // What was typed is theirs to read before they claim it: shown whole.
                    Text {
                        objectName: "mintPrompt"
                        textFormat: Text.PlainText
                        visible: text !== ""
                        Layout.fillWidth: true
                        text: sheet.request ? sheet.request.params.prompt : ""
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(18)
                        font.weight: Font.DemiBold
                        wrapMode: Text.Wrap
                    }
                    Text {
                        textFormat: Text.PlainText
                        visible: sheet.phase !== "ended"
                        Layout.fillWidth: true
                        text: MintUi.PUBLIC_NOTE
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }
                    Repeater {
                        model: sheet.model !== null && sheet.phase !== "ended" ? sheet.model.rows : []
                        delegate: ColumnLayout {
                            id: fact
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 2
                            Text { textFormat: Text.PlainText; Layout.fillWidth: true; text: fact.modelData.label; color: look.dim; font.family: look.sans; font.pixelSize: look.px(13); wrapMode: Text.Wrap }
                            Text { textFormat: Text.PlainText; Layout.fillWidth: true; text: fact.modelData.value; color: look.ink; font.family: look.sans; font.pixelSize: look.px(15); wrapMode: Text.Wrap }
                        }
                    }
                }
            }
        }
    }

    // The status line grows upward, so the buttons under it never move.
    Rectangle {
        id: bar
        objectName: "mintBar"
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: barCol.implicitHeight + 28
        color: look.card
        Rectangle { anchors { left: parent.left; right: parent.right; top: parent.top } height: 1; color: look.line }

        ColumnLayout {
            id: barCol
            x: sheet.edge
            anchors { bottom: parent.bottom; bottomMargin: 14 }
            width: sheet.column
            spacing: 10

            Text {
                objectName: "mintShort"
                textFormat: Text.PlainText
                visible: sheet.phase === "ask" && text !== ""
                Layout.fillWidth: true
                text: sheet.model ? sheet.model.short : ""
                color: look.ink
                font.family: look.sans
                font.pixelSize: look.px(14)
                wrapMode: Text.Wrap
            }
            Text {
                objectName: "mintLine"
                textFormat: Text.PlainText
                visible: text !== ""
                Layout.fillWidth: true
                text: sheet.line
                color: sheet.tone === "good" ? look.good : (sheet.tone === "" ? look.ink : look.brass)
                font.family: look.sans
                font.pixelSize: look.px(15)
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }
            Action {
                look: sheet.look
                visible: sheet.phase === "ask" && sheet.quote !== null && sheet.quote.enough !== true && sheet.faucetUrl !== ""
                label: "Get test LEZ"
                busyLabel: "Asking…"
                working: sheet.faucetBusy
                onPressed: sheet.askFaucet()
            }
            // Claim is there from the start, resting while the check runs: Cancel keeps its place.
            Flow {
                Layout.fillWidth: true
                spacing: 10

                Action {
                    look: sheet.look
                    visible: sheet.phase !== "ended"
                    width: Math.max(implicitWidth, look.px(130))
                    strong: true
                    label: sheet.phase === "ask" && sheet.tone === "bad" && sheet.quote !== null && sheet.quote.enough === true ? "Try again" : "Claim"
                    busyLabel: "Claiming…"
                    working: sheet.phase === "claiming"
                    enabledNow: sheet.phase === "ask" && sheet.quote !== null && sheet.quote.enough === true
                    onPressed: sheet.claim()
                }
                Action {
                    look: sheet.look
                    visible: sheet.phase !== "claiming"
                    strong: sheet.phase === "ended"
                    label: sheet.phase !== "ended" ? "Cancel" : (sheet.appName !== "" ? "Back to " + sheet.appName : "Close")
                    onPressed: sheet.close()
                }
            }
        }
    }
}
