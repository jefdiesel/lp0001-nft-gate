// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (0.9, LP-0001 T4): the sheet for another app's membership proof request.
// Shown before anything is proved: who asks, which collection, why, what the app learns, what
// anyone watching the chain sees, what stays hidden, the cost and the time; then Approve or Not
// now, the proof's progress, and Back to the app. Every word comes from pioneers_ui.mjs
// (Ui.proofSheetModel and the lines Main.qml passes in); this file only lays them out. Main.qml
// holds the state and makes the calls.

import QtQuick
import QtQuick.Layouts
import "kit"

Rectangle {
    id: sheet
    property Look look: Look {}
    // Ui.proofSheetModel(…) for the request shown, or null.
    property var model: null
    // "ask", "approving", "declining", "progress", "done", "failed", "declined", or "gone"
    // (the request ended without an answer here: only `goneLine` shows).
    property string phase: ""
    property string line: ""
    // "", "good" or "bad": the colour of `line`.
    property string lineTone: ""
    property string detail: ""
    property string moreLine: ""
    property string goneLine: ""
    property string backLine: ""
    // Get a top-up is offered here (the built-in wallet, short of LEZ for a proof).
    property bool topupShown: false
    // The faucet's amount and limits for a top-up (Ui.topupRulesLine).
    property string topupRules: ""
    property bool topupBusy: false
    property string topupLine: ""
    property string topupTone: ""
    property bool installBusy: false
    property string installLine: ""

    readonly property bool asking: phase === "ask" || phase === "approving" || phase === "declining"
    readonly property bool ended: phase === "done" || phase === "failed" || phase === "declined"
    readonly property string appName: model ? String(model.app || "") : ""

    signal approve()
    signal decline()
    signal back()
    signal topup()
    signal install()
    signal close()

    objectName: "proofRequestSheet"
    visible: phase !== ""
    Layout.fillWidth: true
    implicitHeight: (phase === "gone" ? goneCol.implicitHeight : sheetCol.implicitHeight) + 28
    radius: 8
    color: look.card
    border.width: 1
    border.color: phase === "gone" ? look.line : look.brass
    Accessible.role: Accessible.Dialog
    Accessible.name: model ? model.title : "Proof request"

    // ── A request that ended before it was answered: one short line ──
    ColumnLayout {
        id: goneCol
        visible: sheet.phase === "gone"
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
        spacing: 8

        Text {
            textFormat: Text.PlainText
            Layout.fillWidth: true
            text: sheet.goneLine
            color: look.ink
            font.family: look.sans
            font.pixelSize: look.px(15)
            wrapMode: Text.Wrap
        }

        Link {
            look: sheet.look
            text: "Close"
            onPressed: sheet.close()
        }
    }

    ColumnLayout {
        id: sheetCol
        visible: sheet.phase !== "gone" && sheet.model !== null
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
        spacing: 10

        Text {
            textFormat: Text.PlainText
            Layout.fillWidth: true
            text: sheet.model ? sheet.model.title : ""
            color: look.ink
            font.family: look.sans
            font.pixelSize: look.px(18)
            font.weight: Font.DemiBold
            wrapMode: Text.Wrap
        }

        Text {
            textFormat: Text.PlainText
            visible: sheet.asking && text !== ""
            Layout.fillWidth: true
            text: sheet.model ? sheet.model.endsLine : ""
            color: look.dim
            font.family: look.sans
            font.pixelSize: look.px(13)
            wrapMode: Text.Wrap
        }

        // ── Before anything is proved ──
        ColumnLayout {
            visible: sheet.asking
            Layout.fillWidth: true
            spacing: 10

            FactRow {
                look: sheet.look
                key: "Asked by"
                value: sheet.model ? sheet.model.askedBy : ""
            }

            Text {
                textFormat: Text.PlainText
                Layout.fillWidth: true
                text: sheet.model ? sheet.model.askedByNote : ""
                color: look.dim
                font.family: look.sans
                font.pixelSize: look.px(13)
                wrapMode: Text.Wrap
            }

            FactRow {
                look: sheet.look
                key: "Collection"
                value: sheet.model ? sheet.model.collection : ""
                tone: sheet.model && sheet.model.collectionOk ? look.ink : look.brass
            }

            FactRow {
                look: sheet.look
                key: "Why"
                value: sheet.model ? sheet.model.purpose : ""
            }

            Text {
                textFormat: Text.PlainText
                Layout.fillWidth: true
                Layout.topMargin: 4
                text: sheet.appName + " learns"
                color: look.ink
                font.family: look.sans
                font.pixelSize: look.px(15)
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }

            Repeater {
                model: sheet.model ? sheet.model.learnsList : []
                delegate: Text {
                    required property var modelData
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                    text: "•  " + String(modelData)
                    color: look.ink
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    wrapMode: Text.Wrap
                }
            }

            Text {
                textFormat: Text.PlainText
                Layout.fillWidth: true
                Layout.topMargin: 4
                text: "Anyone watching the chain sees"
                color: look.ink
                font.family: look.sans
                font.pixelSize: look.px(15)
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }

            Repeater {
                model: sheet.model ? sheet.model.publicList : []
                delegate: Text {
                    required property var modelData
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                    text: "•  " + String(modelData)
                    color: look.ink
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    wrapMode: Text.Wrap
                }
            }

            Text {
                textFormat: Text.PlainText
                Layout.fillWidth: true
                Layout.topMargin: 4
                text: "Stays hidden, from " + sheet.appName + " and from everyone"
                color: look.ink
                font.family: look.sans
                font.pixelSize: look.px(15)
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }

            Repeater {
                model: sheet.model ? sheet.model.hiddenList : []
                delegate: Text {
                    required property var modelData
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                    text: "•  " + String(modelData)
                    color: look.ink
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    wrapMode: Text.Wrap
                }
            }

            FactRow {
                look: sheet.look
                Layout.topMargin: 4
                key: "Cost"
                value: sheet.model ? sheet.model.cost + " " + sheet.model.have : ""
            }

            FactRow {
                look: sheet.look
                key: "Time"
                value: sheet.model ? sheet.model.time : ""
            }

            Text {
                textFormat: Text.PlainText
                Layout.fillWidth: true
                text: sheet.model ? sheet.model.replace : ""
                color: look.dim
                font.family: look.sans
                font.pixelSize: look.px(13)
                wrapMode: Text.Wrap
            }

            Text {
                textFormat: Text.PlainText
                visible: text !== ""
                Layout.fillWidth: true
                text: sheet.model ? sheet.model.blocker : ""
                color: look.brass
                font.family: look.sans
                font.pixelSize: look.px(15)
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }

            // Wraps on narrow windows (390 px: Approve, Get a top-up and Not now).
            Flow {
                Layout.fillWidth: true
                spacing: 10

                Action {
                    look: sheet.look
                    strong: true
                    label: sheet.lineTone === "bad" ? "Try again" : "Approve"
                    busyLabel: "Starting…"
                    working: sheet.phase === "approving"
                    enabledNow: sheet.phase === "ask" && sheet.model !== null && sheet.model.canApprove
                    onPressed: sheet.approve()
                }
                Action {
                    look: sheet.look
                    visible: sheet.model !== null && sheet.model.needsProver
                    label: "Install proving tools"
                    busyLabel: "Installing…"
                    working: sheet.installBusy
                    enabledNow: sheet.phase === "ask" && !sheet.installBusy
                    onPressed: sheet.install()
                }
                Action {
                    look: sheet.look
                    visible: sheet.topupShown && sheet.model !== null && sheet.model.needsTopup
                    label: "Get a top-up"
                    busyLabel: "Asking…"
                    working: sheet.topupBusy
                    enabledNow: sheet.phase === "ask" && !sheet.topupBusy
                    onPressed: sheet.topup()
                }
                Action {
                    look: sheet.look
                    label: "Not now"
                    busyLabel: "Saying no…"
                    working: sheet.phase === "declining"
                    enabledNow: sheet.phase === "ask"
                    onPressed: sheet.decline()
                }
            }

            // What a top-up gives, beside its button (until the press has its own line).
            Text {
                textFormat: Text.PlainText
                visible: sheet.topupShown && sheet.model !== null && sheet.model.needsTopup && sheet.topupLine === "" && sheet.topupRules !== ""
                Layout.fillWidth: true
                text: sheet.topupRules
                color: look.dim
                font.family: look.sans
                font.pixelSize: look.px(13)
                wrapMode: Text.Wrap
            }

            Text {
                textFormat: Text.PlainText
                visible: sheet.installLine !== "" && sheet.model !== null && sheet.model.needsProver
                Layout.fillWidth: true
                text: sheet.installLine
                color: look.ink
                font.family: look.sans
                font.pixelSize: look.px(14)
                wrapMode: Text.Wrap
            }
        }

        // The status line: what a press did (at once), or the proof's progress once approved.
        Text {
            textFormat: Text.PlainText
            visible: sheet.line !== ""
            Layout.fillWidth: true
            text: sheet.line
            color: sheet.lineTone === "good" ? look.good : (sheet.lineTone === "bad" ? look.brass : look.ink)
            font.family: look.sans
            font.pixelSize: look.px(sheet.asking ? 15 : 17)
            font.weight: Font.DemiBold
            wrapMode: Text.Wrap
        }

        Text {
            textFormat: Text.PlainText
            visible: sheet.detail !== "" && !sheet.asking
            Layout.fillWidth: true
            text: sheet.detail
            color: look.dim
            font.family: look.sans
            font.pixelSize: look.px(13)
            wrapMode: Text.Wrap
        }

        Text {
            textFormat: Text.PlainText
            visible: sheet.phase === "progress"
            Layout.fillWidth: true
            text: "Keep Basecamp open. You can go back to " + sheet.appName + " now: it shows the same progress."
            color: look.dim
            font.family: look.sans
            font.pixelSize: look.px(13)
            wrapMode: Text.Wrap
        }

        Text {
            textFormat: Text.PlainText
            visible: sheet.topupLine !== ""
            Layout.fillWidth: true
            text: sheet.topupLine
            color: sheet.topupTone === "good" ? look.good : (sheet.topupTone === "bad" ? look.brass : look.ink)
            font.family: look.sans
            font.pixelSize: look.px(14)
            wrapMode: Text.Wrap
        }

        Flow {
            visible: !sheet.asking
            Layout.fillWidth: true
            spacing: 10

            Action {
                look: sheet.look
                strong: sheet.ended
                label: "Back to " + sheet.appName
                onPressed: sheet.back()
            }
            Action {
                look: sheet.look
                visible: sheet.topupShown && sheet.phase === "failed"
                label: "Get a top-up"
                busyLabel: "Asking…"
                working: sheet.topupBusy
                enabledNow: !sheet.topupBusy
                onPressed: sheet.topup()
            }
            Link {
                look: sheet.look
                visible: sheet.ended
                height: 38
                verticalAlignment: Text.AlignVCenter
                text: "Close"
                onPressed: sheet.close()
            }
        }

        Text {
            textFormat: Text.PlainText
            visible: sheet.backLine !== ""
            Layout.fillWidth: true
            text: sheet.backLine
            color: look.dim
            font.family: look.sans
            font.pixelSize: look.px(13)
            wrapMode: Text.Wrap
        }

        Text {
            textFormat: Text.PlainText
            visible: sheet.moreLine !== ""
            Layout.fillWidth: true
            text: sheet.moreLine
            color: look.dim
            font.family: look.sans
            font.pixelSize: look.px(13)
            wrapMode: Text.Wrap
        }
    }
}
