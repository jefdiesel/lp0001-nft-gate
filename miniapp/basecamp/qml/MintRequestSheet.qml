// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (0.10.0): the one sheet for an NFT another app asks to claim from a prompt
// (`lez.nft.mint`). It holds its own state. `host` makes the calls (callModule, parseJson), sends
// the answer (respondTo; Basecamp takes one answer a request) and brings the asking app forward
// again (bringForward). 0.10.2: it fills the window, so nothing else of Logos Pioneers shows
// meanwhile. 0.10.3: the buttons stand beside the picture, right under the facts. Only a window
// too small for that keeps them at its bottom edge, under facts that scroll.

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
    // This one ended because an earlier claim of it may still land: it can be claimed again.
    property bool canRepeat: false
    // The person chose that.
    property bool again: false
    readonly property bool maybeSent: quote !== null && quote.maybe_sent === true
    property string jobId: ""
    property bool faucetBusy: false
    // Names Wallet is installed: it can send LEZ here (0.10.4).
    property bool namesWallet: false
    property bool namesBusy: false
    // When LEZ was last sent here (ms; 0: none on its way). Kept when the sheet closes: the next
    // claim waits for the same LEZ.
    property double lezSentMs: 0
    readonly property bool lezOnItsWay: lezSentMs > 0
    // Counts what was asked of Names, so an answer for a closed sheet is dropped.
    property int namesAsk: 0
    readonly property var model: MintUi.sheet(quote)
    readonly property bool busy: request !== null && phase !== "ended"
    readonly property string appName: request ? MintUi.appLabel(request.requester, model ? model.name : "") : ""
    // The picture of what is claimed, drawn from the prompt; "" when no module draws it.
    // A random collection shows a "?" card, then the piece that was claimed (0.12.1).
    readonly property bool random: request !== null && request.params.prompt === ""
    readonly property string pictureUri: !request ? "" : random ? MintUi.randomPicture(quote, said) : MintUi.pictureUri(request.params)
    // That picture as it was read, or null (from Main).
    property var pictureArt: null
    readonly property bool mystery: random && pictureArt === null
    // The claimed piece, to download or share, or null.
    readonly property var mine: random && phase === "ended" && said !== null && said.state === "landed" && typeof said.row === "number" && pictureArt !== null && pictureArt.piece
        ? { config: request.params.config, row: String(said.row), name: String(pictureArt.piece.name || ""), n: said.row + 1, copies: pictureArt.piece.of, picture: true, holding: String(said.holding || "") } : null
    // When the claim was first seen waiting for its block (ms; 0: it isn't).
    property double sentSinceMs: 0
    property int slowAfterMs: MintUi.SLOW_AFTER_MS
    property bool slow: false
    // How the claim ended (the answer), or null.
    property var said: null
    readonly property var got: random ? MintUi.gotRows(said, pictureArt, quote ? quote.collection.copies : 0) : []
    onGotChanged: {
        if (got.length > 0 && pieceLate.running) { pieceLate.stop(); landed() }
    }
    onMineChanged: if (mine !== null) gotLate()
    // The piece came out after the claim had been answered without it.
    property bool drawnLate: false
    // The row that was last said (-1: none), and whether it can still change.
    property int toldRow: -1
    property bool watching: false
    property bool looking: false
    property int watchEveryMs: MintUi.WATCH_EVERY_MS
    // Draws `pictureUri` at `side` pixels (Main's own picture box).
    property Component picture: null
    readonly property bool narrow: width < 560
    readonly property int edge: narrow ? 16 : look.edge
    readonly property real column: Math.max(0, Math.min(narrow ? look.pageWidth : 960, width - edge * 2))
    // The picture's side: whole steps of an 80-square drawing.
    readonly property real side: narrow ? 160 : (column >= 860 && height >= 640 ? 400 : (column >= 640 && height >= 520 ? 320 : 240))
    readonly property int gap: 28
    // Where the buttons go beside the picture: under the facts, or level with its lower edge.
    // Kept clear of the status line, so the buttons don't move when it changes.
    readonly property real besideY: edge + body.y + Math.max(factsCol.implicitHeight + 20, (pictureBox.active ? side : 300) - buttons.implicitHeight)
    readonly property bool canAskFaucet: phase === "ask" && quote !== null && quote.enough !== true && faucetUrl !== ""
    // Only to an account the chain knows already: a new one is paid by its initial key (the faucet).
    readonly property bool canAskNames: namesWallet && phase === "ask" && quote !== null && quote.enough !== true && /[1-9]/.test(String(quote.balance || ""))
    readonly property string shortWords: phase === "ask" && model ? model.short : ""
    // Beside the picture until it doesn't fit there, then at the window's edge until the window or
    // the request changes. Worked out as a step, not a binding: the words wrap differently in the
    // two places, so each could make the other true, for ever (0.10.6).
    property bool tooTall: false
    readonly property bool beside: !narrow && !tooTall
    readonly property bool overBeside: beside && besideY + barCol.implicitHeight + 24 > height
    onOverBesideChanged: Qt.callLater(settle)
    onWidthChanged: { tooTall = false; Qt.callLater(settle) }
    onHeightChanged: { tooTall = false; Qt.callLater(settle) }
    function settle() { if (overBeside) tooTall = true }

    signal landed()
    // Sent, and no block showed it while the sheet waited.
    signal onItsWay(string prompt, bool random)
    // LEZ may have been spent: the page reads its balances again.
    signal paid()

    objectName: "mintRequestSheet"
    visible: request !== null
    color: look.slate
    Accessible.role: Accessible.Dialog
    Accessible.name: title.text

    function open(requestId, params, requester) {
        var p = MintUi.plain(params)
        // The same app asks for another one while this one only waits for Claim: the new one is
        // what the person wants to see. Another app never takes the place of what is on screen.
        if (busy && phase !== "claiming" && request.requester !== "" && String(requester || "") === request.requester) {
            if (namesBusy) host.stopNamesPayment()
            respond(MintUi.answer(false, "cancelled", MintUi.REPLACED, request.params))
        } else if (busy) {
            host.respondTo(requestId, MintUi.answer(false, "refused", phase === "claiming" ? MintUi.BUSY : MintUi.WAITING, p))
            return
        }
        request = { id: requestId, params: p, requester: String(requester || ""), received: Date.now() }
        quote = null
        said = null
        jobId = ""
        answered = false
        canRepeat = false
        again = false
        drawnLate = false
        toldRow = -1
        watching = false
        looking = false
        waited(false)
        faucetBusy = false
        namesBusy = false
        namesAsk += 1
        page.contentY = 0
        tooTall = false
        Qt.callLater(settle)
        if (p.version !== "1") { end(MintUi.answer(false, "refused", MintUi.UPDATE, p)); return }
        check(0)
    }

    // Answers once. The sheet stays with how it ended.
    function respond(data) {
        if (answered || !request) return
        answered = true
        host.respondTo(request.id, data)
    }

    // Whether the claim waits for its block now, and whether it does for too long.
    function waited(now) {
        sentSinceMs = !now ? 0 : sentSinceMs > 0 ? sentSinceMs : Date.now()
        slow = now && Date.now() - sentSinceMs >= slowAfterMs
    }

    // How the claim stands now: its piece came out after the answer, or its block was replaced and
    // it is drawn again (0.12.2). The app that asked has its one answer already.
    function lookAgain() {
        if (looking || !request || !said) return
        var asked = request.id
        looking = true
        host.callModule(coreModule, "mint", ["claimed", JSON.stringify({ config: request.params.config, holding: String(said.holding || "") })], function(raw) {
            sheet.looking = false
            var res = host.parseJson(raw)
            if (!res || res.ok !== true || !res.answer || !sheet.request || sheet.request.id !== asked || sheet.phase !== "ended") return
            sheet.changed(res.answer)
            if (res.settled === true) sheet.watching = false
        }, 15000)
    }
    function changed(now) {
        var row = typeof now.row === "number" ? now.row : -1
        var was = typeof said.row === "number" ? said.row : -1
        if (row === was && now.number === said.number) return
        drawnLate = false
        if (row < 0) {
            said = now
            line = MintUi.REDRAWING
            tone = "pending"
        } else if (toldRow >= 0 && row !== toldRow) {
            said = now
            line = MintUi.redrawnWords(now.piece)
            tone = "good"
            landed()
        } else {
            drawnLate = true
            pieceLate.restart()
            said = now
            if (mine !== null) gotLate()
        }
        if (row < 0) return
        toldRow = row
        // Fresh again.
        watching = true
        watchEnd.restart()
    }
    function gotLate() {
        if (!drawnLate) return
        drawnLate = false
        line = "You got " + mine.name + "."
        tone = "good"
    }

    function end(data) {
        phase = "ended"
        waited(false)
        said = data
        line = undrawn ? MintUi.SURE : String(data.message || "")
        tone = data.state === "landed" ? "good" : (data.ok === true ? "pending" : "bad")
        respond(data)
        watching = random && data.state === "landed"
        toldRow = watching && typeof data.row === "number" ? data.row : -1
        // The page's reads wait behind the piece's picture: the core answers one call at a time.
        if (data.state === "landed" && random && typeof data.row === "number" && got.length === 0) pieceLate.restart()
        else if (data.state === "landed") landed()
        else if (data.state === "working") onItsWay(random && model ? model.name : String(data.prompt || ""), random)
        if (quote) paid()
    }

    // Cancel, or done: answers, then takes the person back to the app they came from (Basecamp
    // leaves them here: this intent is a hand-off).
    function close() {
        if (!request || (phase === "claiming" && !slow)) return
        // It is sent, and the core goes on with it.
        if (phase === "claiming") {
            jobId = ""
            respond(MintUi.answer(true, "working", MintUi.WORKING, request.params))
            onItsWay(random && model ? model.name : request.params.prompt, random)
            paid()
        }
        waited(false)
        watching = false
        var from = request.requester
        if (pieceLate.running) { pieceLate.stop(); landed() }
        if (namesBusy) { namesBusy = false; host.stopNamesPayment() }
        namesAsk += 1
        respond(MintUi.answer(false, "cancelled", MintUi.CANCELLED, request.params))
        request = null
        phase = ""
        line = ""
        if (from !== "") host.bringForward(from)
    }

    // The second yes, first half: the page asks anew, and Claim there is the other half.
    function askAgain() {
        if (phase !== "ended" || !canRepeat) return
        canRepeat = false
        again = true
        quote = null
        said = null
        check(0)
    }

    // `tries`: just after Logos Pioneers opens, its helper may still be being set up.
    function check(tries) {
        var asked = request.id
        if (!quote) { phase = "checking"; line = random ? MintUi.CHECKING_RANDOM : MintUi.CHECKING; tone = "pending" }
        host.callModule(coreModule, "mint", ["quote", MintUi.coreArgs(request.params, again)], function(raw) {
            if (!sheet.request || sheet.request.id !== asked || sheet.phase === "claiming" || sheet.phase === "ended") return
            var res = host.parseJson(raw)
            if (res && res.retry_soon === true && tries < 6) { checkLater.tries = tries + 1; checkLater.restart(); return }
            if (res && res.ok === true && !res.already) {
                if (res.enough === true) sheet.lezSentMs = 0
                if (!sheet.quote) { sheet.line = sheet.lezOnItsWay ? MintUi.ON_ITS_WAY : ""; sheet.tone = sheet.lezOnItsWay ? "pending" : "" }
                // The faucet's LEZ arrived.
                else if (sheet.quote.enough !== true && res.enough === true) { sheet.line = ""; sheet.tone = ""; sheet.paid() }
                sheet.quote = res
                sheet.phase = "ask"
                if (sheet.maybeSent && sheet.line === "") { sheet.line = MintUi.MAYBE_SENT; sheet.tone = "pending" }
                return
            }
            if (res && res.answer) { sheet.canRepeat = res.maybe_sent === true; sheet.end(res.answer); return }
            if (!sheet.quote) sheet.end(MintUi.answer(false, "refused", MintUi.NO_CORE, sheet.request.params))
        }, 45000)
    }

    function claim() {
        if (phase !== "ask" || !quote || quote.enough !== true) return
        phase = "claiming"
        line = MintUi.STARTING
        tone = "pending"
        startJob(false)
        // The parts of a random collection are read meanwhile, so its piece shows at once.
        if (random) host.callModule(coreModule, "cid_pixels", [String(quote.collection.uri) + "#row=0", "160"], function() {}, 60000)
    }

    function startJob(second) {
        host.callModule(coreModule, "start", ["prompt_claim", MintUi.coreArgs(request.params, again || maybeSent)], function(raw) {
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
        waited(false)
        // After a second yes the app was answered already, and it can still be tried again.
        if ((answered && !again) || (data && data.state === "taken")) {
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
            else {
                sheet.waited(job.step === "claiming")
                sheet.line = sheet.slow ? MintUi.SLOW : String(job.words || sheet.line)
            }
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
            if (ok) sheet.lezSentMs = Date.now()
            sheet.line = ok ? MintUi.FAUCET_SENT : MintUi.faucetWords(res)
            sheet.tone = ok ? "pending" : "bad"
        }, 25000)
    }

    // Sent LEZ that never came: the buttons that ask for it come back.
    function stopWaiting() {
        if (!lezOnItsWay || Date.now() - lezSentMs < MintUi.ARRIVES_WITHIN_MS) return
        lezSentMs = 0
        line = MintUi.NOT_ARRIVED
        tone = "pending"
    }

    // Names Wallet shows the payment and the person approves it there.
    function askNames() {
        if (namesBusy || !quote) return
        var asked = ++namesAsk
        namesBusy = true
        line = "Asking Names Wallet…"
        tone = "pending"
        host.payFromNames(quote.account, MintUi.FROM_NAMES, function(words, state) {
            if (asked !== sheet.namesAsk || !sheet.request) return
            if (state !== "open") sheet.namesBusy = false
            if (state === "sent") sheet.lezSentMs = Date.now()
            if (sheet.phase !== "ask" || (sheet.quote && sheet.quote.enough === true)) return
            sheet.line = state === "sent" ? MintUi.NAMES_SENT : words
            sheet.tone = state === "failed" ? "bad" : "pending"
            if (state === "sent") sheet.check(0)
        })
    }

    readonly property bool undrawn: random && phase === "ended" && said !== null && said.state === "landed" && typeof said.row !== "number"
    Timer { interval: sheet.watchEveryMs; repeat: true; running: sheet.undrawn; onTriggered: sheet.lookAgain() }
    Timer { interval: sheet.watchEveryMs; repeat: true; running: sheet.watching && !sheet.undrawn; onTriggered: sheet.lookAgain() }
    Timer { id: watchEnd; interval: MintUi.WATCH_FOR_MS; running: sheet.watching; onTriggered: sheet.watching = false }
    Timer { id: pieceLate; interval: 20000; onTriggered: sheet.landed() }
    Timer { id: checkLater; property int tries: 0; interval: 5000; onTriggered: if (sheet.request && sheet.phase === "checking") sheet.check(tries) }
    Timer { interval: 2000; repeat: true; running: sheet.jobId !== ""; onTriggered: sheet.poll() }
    Timer { interval: MintUi.CHECK_AGAIN_MS; repeat: true; running: sheet.phase === "ask" && sheet.quote !== null && sheet.quote.enough !== true; onTriggered: { sheet.stopWaiting(); sheet.check(0) } }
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

    // A piece nobody has seen yet.
    Component {
        id: mysteryCard
        Rectangle {
            objectName: "mintMystery"
            color: look.card
            border.width: 1
            border.color: look.line
            radius: 8
            Accessible.role: Accessible.Graphic
            Accessible.name: "A piece that isn't drawn yet"
            Text { anchors.centerIn: parent; textFormat: Text.PlainText; text: "?"; color: look.brass; font.family: look.sans; font.pixelSize: Math.round(parent.height * 0.5); font.weight: Font.DemiBold }
        }
    }

    // Keeps presses and the wheel from the page underneath.
    MouseArea { anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.AllButtons; onWheel: function(wheel) { wheel.accepted = true } }

    Flickable {
        id: page
        objectName: "mintPage"
        anchors { left: parent.left; right: parent.right; top: parent.top; bottom: sheet.beside ? parent.bottom : bar.top }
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
                id: body
                Layout.fillWidth: true
                columns: sheet.narrow ? 1 : 2
                columnSpacing: sheet.gap
                rowSpacing: 14

                Loader {
                    id: pictureBox
                    objectName: "mintPicture"
                    active: sheet.random || (sheet.pictureUri !== "" && sheet.picture !== null)
                    visible: active
                    sourceComponent: sheet.mystery ? mysteryCard : sheet.picture
                    Layout.preferredWidth: sheet.side
                    Layout.preferredHeight: sheet.side
                    Layout.alignment: Qt.AlignTop | Qt.AlignLeft
                }

                ColumnLayout {
                    id: factsCol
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
                        text: sheet.random ? MintUi.RANDOM_NOTE : MintUi.PUBLIC_NOTE
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }
                    Text {
                        objectName: "mintNotDrawn"
                        textFormat: Text.PlainText
                        visible: sheet.random && sheet.said !== null && sheet.said.state === "landed" && sheet.got.length === 0
                        Layout.fillWidth: true
                        text: sheet.said !== null && typeof sheet.said.row === "number" ? MintUi.READING_PIECE : MintUi.NOT_DRAWN_YET
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }
                    PieceShare {
                        look: sheet.look
                        host: sheet.host
                        coreModule: sheet.coreModule
                        piece: sheet.mine
                        onOutdated: sheet.lookAgain()
                        Layout.fillWidth: true
                    }
                    Repeater {
                        model: sheet.phase === "ended" ? sheet.got : sheet.model !== null ? sheet.model.rows : []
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

    // Beside the picture the status is under the buttons; at the window's bottom edge it is above
    // them and grows upward. Either way the buttons never move.
    Rectangle {
        id: bar
        objectName: "mintBar"
        x: sheet.beside ? sheet.edge + body.x + factsCol.x : 0
        y: sheet.beside ? sheet.besideY : sheet.height - height
        width: sheet.beside ? factsCol.width : sheet.width
        height: barCol.implicitHeight + (sheet.beside ? 0 : 28)
        color: sheet.beside ? "transparent" : look.card
        Rectangle { visible: !sheet.beside; anchors { left: parent.left; right: parent.right; top: parent.top } height: 1; color: look.line }

        GridLayout {
            id: barCol
            x: sheet.beside ? 0 : sheet.edge
            y: sheet.beside ? 0 : 14
            width: sheet.beside ? bar.width : sheet.column
            columns: 1
            rowSpacing: 10

            // Claim is there from the start, resting while the check runs: Cancel keeps its place.
            Flow {
                id: buttons
                Layout.row: sheet.beside ? 0 : 3
                Layout.fillWidth: true
                spacing: 10

                Action {
                    look: sheet.look
                    visible: sheet.phase !== "ended" || sheet.canRepeat
                    width: Math.max(implicitWidth, look.px(130))
                    strong: sheet.phase !== "ended"
                    label: sheet.canRepeat || sheet.maybeSent ? MintUi.AGAIN : sheet.phase === "ask" && sheet.tone === "bad" && sheet.quote !== null && sheet.quote.enough === true ? "Try again" : "Claim"
                    busyLabel: "Claiming…"
                    working: sheet.phase === "claiming"
                    enabledNow: sheet.canRepeat || (sheet.phase === "ask" && sheet.quote !== null && sheet.quote.enough === true)
                    onPressed: sheet.canRepeat ? sheet.askAgain() : sheet.claim()
                }
                Action {
                    look: sheet.look
                    visible: sheet.phase !== "claiming" || sheet.slow
                    strong: sheet.phase === "ended"
                    width: Math.min(implicitWidth, parent.width)
                    label: sheet.phase === "claiming" ? "Close" : sheet.phase !== "ended" ? "Cancel" : (sheet.appName !== "" ? "Back to " + sheet.appName : "Close")
                    onPressed: sheet.close()
                }
            }
            Text {
                objectName: "mintLine"
                textFormat: Text.PlainText
                visible: text !== ""
                Layout.row: 1
                Layout.fillWidth: true
                text: sheet.line
                color: sheet.tone === "good" ? look.good : (sheet.tone === "" ? look.ink : look.brass)
                font.family: look.sans
                font.pixelSize: look.px(15)
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }
            ColumnLayout {
                Layout.row: 2
                Layout.fillWidth: true
                visible: sheet.canAskFaucet || sheet.canAskNames || sheet.shortWords !== ""
                spacing: 10
                Text {
                    objectName: "mintShort"
                    textFormat: Text.PlainText
                    visible: text !== ""
                    Layout.fillWidth: true
                    text: sheet.shortWords
                    color: look.ink
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    wrapMode: Text.Wrap
                }
                Action {
                    look: sheet.look
                    visible: sheet.canAskNames
                    strong: true
                    label: MintUi.FROM_NAMES_LABEL
                    // Never wider than the page: its words wrap instead (0.10.6).
                    Layout.fillWidth: true
                    Layout.maximumWidth: implicitWidth
                    busyLabel: sheet.namesBusy ? "Waiting for Names Wallet…" : "On its way…"
                    working: sheet.namesBusy || sheet.lezOnItsWay
                    onPressed: sheet.askNames()
                }
                Action {
                    look: sheet.look
                    visible: sheet.canAskFaucet && !(sheet.canAskNames && sheet.lezOnItsWay)
                    label: "Get test LEZ"
                    busyLabel: sheet.faucetBusy ? "Asking…" : "On its way…"
                    working: sheet.faucetBusy || sheet.lezOnItsWay
                    onPressed: sheet.askFaucet()
                }
            }
        }
    }
}
