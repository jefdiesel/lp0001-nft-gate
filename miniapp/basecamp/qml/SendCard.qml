// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (0.11.0): sending one held NFT to another wallet's account. It holds its own
// state, so it stays with its result after the copy has left the page. `host` makes the calls
// (callModule, parseJson, findLostStart) and copies text (copyToClipboard).

import QtQuick
import QtQuick.Layouts
import "kit"
import "send_ui.mjs" as SendUi

Rectangle {
    id: card
    property Look look: Look {}
    property var host: null
    property string coreModule: ""
    property string nftProgram: ""
    // Which of the host's Copy links was just pressed.
    property string copiedFor: ""

    // The copy being sent, as listed when Send was pressed; null: closed.
    property var copy: null
    property bool ownPicture: false
    // "paste", "checking", "confirm", "sending", "waiting" (sent, not in a block yet) or "ended".
    property string phase: ""
    property string link: ""
    property var quote: null
    property string line: ""
    // "", "good", "pending" or "bad".
    property string tone: ""
    property string next: ""
    property string jobId: ""
    // Counts the checks, so an answer to an earlier one is dropped.
    property int run: 0
    readonly property bool opened: copy !== null
    readonly property bool typing: phase === "paste" || phase === "checking"
    readonly property string shortWords: phase === "confirm" ? SendUi.shortLine(quote) : ""

    // `gone`: it left this wallet for good. Else a send of it may be on its way.
    signal moved(string holding, bool gone)
    signal paid()

    objectName: "sendCard"
    visible: opened
    Layout.fillWidth: true
    implicitHeight: col.implicitHeight + 28
    radius: 8
    color: look.card
    border.width: 1
    border.color: look.line

    function open(held, hasOwnPicture) {
        if (phase === "sending") return
        copy = held
        ownPicture = hasOwnPicture === true
        phase = "paste"
        link = SendUi.link(nftProgram, held)
        quote = null
        next = ""
        jobId = ""
        accountField.text = ""
        say("", "")
        var asked = ++run
        host.callModule(coreModule, "nft_send", ["quote", SendUi.args(copy.holding, "")], function(raw) {
            if (asked !== card.run) return
            var res = host.parseJson(raw)
            if (res && res.ok === true) { card.link = String(res.link || ""); return }
            card.refused(res)
        }, 20000)
    }

    function close() {
        if (phase === "sending") return
        run += 1
        copy = null
        phase = ""
        jobId = ""
        accountField.text = ""
    }

    function say(words, how) { line = words; tone = how }

    function refused(res) {
        var r = SendUi.refusal(res)
        if (res && res.link) link = String(res.link)
        phase = "paste"
        quote = null
        next = r.next
        say(r.words, "bad")
    }

    function checkFor(account) {
        accountField.text = account
        check()
    }

    // Reads the account on chain. Nothing is sent.
    function check() {
        if (phase !== "paste" && phase !== "confirm") return
        if (accountField.text.trim() === "") { next = ""; say(SendUi.PASTE_FIRST, "bad"); return }
        phase = "checking"
        next = ""
        say(SendUi.CHECKING, "pending")
        var asked = ++run
        var sent = host.callModule(coreModule, "nft_send", ["quote", SendUi.args(copy.holding, accountField.text)], function(raw) {
            if (asked !== card.run) return
            var res = host.parseJson(raw)
            if (!res || res.ok !== true) { card.refused(res); return }
            card.quote = res
            card.phase = "confirm"
            card.say("", "")
        }, 45000)
        if (!sent) refused(null)
    }

    function back() {
        if (phase !== "confirm") return
        run += 1
        phase = "paste"
        quote = null
        say("", "")
    }

    // To the account that was checked and shown, whatever the field says now.
    function send() {
        if (phase !== "confirm" || !quote || quote.enough !== true) return
        phase = "sending"
        say(SendUi.STARTING, "pending")
        host.callModule(coreModule, "start", ["nft_send", SendUi.args(quote.holding, "Public/" + quote.to)], function(raw) {
            var res = host.parseJson(raw)
            if (res && res.ok === true && res.job_id) { card.jobId = String(res.job_id); return }
            if (res && res.ok === false && !/^\s*(timeout|timed out)\.?\s*$/i.test(String(res.error || ""))) { card.ended(String(res.error || ""), "bad"); return }
            // No answer: it may have started. The core says, and nothing is sent again.
            card.say(SendUi.NOT_CONFIRMED, "pending")
            host.findLostStart("nft_send", "", function(id) { card.jobId = id }, function() { card.phase = "confirm"; card.check() })
        }, 20000)
    }

    function ended(words, how) {
        phase = "ended"
        jobId = ""
        say(words, how)
        paid()
        moved(copy.holding, how === "good")
    }

    function poll() {
        var asked = jobId
        host.callModule(coreModule, "job", [asked], function(raw) {
            var job = host.parseJson(raw)
            if (!job || job.ok !== true || asked !== card.jobId) return
            var words = String(job.words || job.error || "")
            if (job.state === "done") card.ended(words, "good")
            else if (job.state === "failed") card.ended(String(job.error || words), "bad")
            else if (job.state === "not_seen_yet") {
                if (card.phase !== "waiting") { card.phase = "waiting"; card.moved(card.copy.holding, false) }
                card.say(words, "pending")
            } else card.say(words !== "" ? words : card.line, "pending")
        }, 15000)
    }

    Timer { interval: card.phase === "waiting" ? 6000 : 1500; repeat: true; running: card.jobId !== ""; onTriggered: card.poll() }

    component Words: Text {
        textFormat: Text.PlainText
        visible: text !== ""
        Layout.fillWidth: true
        color: card.look.dim
        font.family: card.look.sans
        font.pixelSize: card.look.px(14)
        wrapMode: Text.Wrap
    }

    ColumnLayout {
        id: col
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
        spacing: 12

        Words {
            text: card.phase === "confirm" ? "Send this NFT?" : (card.phase === "ended" || card.phase === "waiting" ? "Your send" : "Send this NFT")
            color: card.look.ink
            font.pixelSize: card.look.px(18)
            font.weight: Font.DemiBold
        }

        ColumnLayout {
            visible: card.typing
            Layout.fillWidth: true
            spacing: 12

            Words { text: SendUi.INTRO; color: card.look.ink }

            ColumnLayout {
                visible: card.link !== ""
                Layout.fillWidth: true
                spacing: 6
                Words { objectName: "sendLink"; text: card.link; color: card.look.ink; font.family: card.look.mono; font.pixelSize: card.look.px(13); wrapMode: Text.WrapAnywhere }
                Link {
                    look: card.look
                    text: card.copiedFor === "send-link" ? "Copied." : "Copy link"
                    onPressed: card.host.copyToClipboard(card.link, "send-link")
                }
            }

            Words { text: SendUi.IN_NAMES }

            Words { text: "The account they send you"; color: card.look.ink; font.weight: Font.DemiBold }
            Field {
                id: accountField
                objectName: "sendAccount"
                look: card.look
                Layout.fillWidth: true
                code: true
                size: 14
                hint: SendUi.HINT
                enabled: card.phase !== "checking"
                onTextChanged: if (card.phase === "paste" && card.tone === "bad") { card.next = ""; card.say("", "") }
                onAccepted: card.check()
            }
        }

        Repeater {
            model: card.phase === "confirm" || card.phase === "sending" ? SendUi.confirmRows(card.quote) : []
            delegate: ColumnLayout {
                id: fact
                required property var modelData
                Layout.fillWidth: true
                spacing: 2
                Words { text: fact.modelData.label; font.pixelSize: card.look.px(13) }
                Words { text: fact.modelData.value; color: card.look.ink; font.family: fact.modelData.code ? card.look.mono : card.look.sans; font.pixelSize: card.look.px(fact.modelData.code ? 14 : 15); wrapMode: fact.modelData.code ? Text.WrapAnywhere : Text.Wrap }
            }
        }
        Words { visible: text !== "" && card.phase === "confirm"; text: SendUi.staysLine(card.copy, card.ownPicture) }
        Words { visible: card.phase === "confirm" && card.quote !== null && card.quote.earlier === true; text: SendUi.EARLIER; color: card.look.brass }
        Words { visible: card.phase === "confirm"; text: SendUi.FOR_GOOD; color: card.look.ink; font.weight: Font.DemiBold }
        Words { text: card.shortWords; color: card.look.brass }

        Words {
            objectName: "sendLine"
            text: card.line
            color: card.tone === "good" ? card.look.good : (card.tone === "" ? card.look.ink : card.look.brass)
            font.pixelSize: card.look.px(15)
            font.weight: Font.DemiBold
        }
        Words { text: card.next; color: card.look.ink }

        Flow {
            Layout.fillWidth: true
            spacing: 10
            Action {
                look: card.look
                visible: card.typing
                strong: true
                label: "Check account"
                busyLabel: "Checking…"
                working: card.phase === "checking"
                onPressed: card.check()
            }
            Action {
                look: card.look
                visible: card.phase === "sending" || (card.phase === "confirm" && card.shortWords === "")
                strong: true
                grave: true
                label: "Send NFT"
                busyLabel: "Sending…"
                working: card.phase === "sending"
                onPressed: card.send()
            }
            Action {
                look: card.look
                visible: card.phase === "confirm" && card.shortWords !== ""
                strong: true
                label: "Check again"
                onPressed: card.check()
            }
            Action {
                look: card.look
                visible: card.phase === "confirm"
                label: "Back"
                onPressed: card.back()
            }
            Action {
                look: card.look
                visible: card.opened && card.phase !== "sending" && card.phase !== "confirm"
                label: card.typing ? "Cancel" : "Close"
                onPressed: card.close()
            }
        }
    }
}
