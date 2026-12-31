// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (0.9, LP-0001 T4): the sheet for another app's membership proof request.
// Shown before anything is proved: who asks, which collection, why, what the app learns, what
// anyone watching the chain sees, what stays hidden, the cost and the time; then Approve or Not
// now, the proof's progress, and Back to the app. Every word comes from pioneers_ui.mjs
// (Ui.proofSheetModel and the lines Main.qml passes in); this file only lays them out. Main.qml
// holds the state and makes the calls.
// While asking (0.9) the sheet fits the window (`maxHeight`): the title and the buttons stay in
// view, and the facts between them scroll, with a bar and "More below" while there is more.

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
    // The most the sheet may take while asking (px; 0: no limit): Main.qml passes the window's.
    property real maxHeight: 0

    readonly property int gap: 10
    // The facts' share of the sheet while asking: what the title and the buttons leave.
    readonly property real bodyRoom: maxHeight > 0
        ? Math.max(120, maxHeight - 28 - headCol.implicitHeight - footCol.implicitHeight - (moreCue.visible ? moreCue.implicitHeight + gap : 0) - gap * 2)
        : bodyCol.implicitHeight
    readonly property bool moreBelow: bodyFlick.interactive && bodyFlick.contentY + bodyFlick.height < bodyFlick.contentHeight - 2

    readonly property bool asking: phase === "ask" || phase === "approving" || phase === "declining"
    readonly property bool ended: phase === "done" || phase === "failed" || phase === "declined"
    // The app as the sheet names it ("My Club (my_club_ui)"): its module name is model.app.
    readonly property string appName: model ? String(model.appLabel || model.app || "") : ""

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
        spacing: sheet.gap

        // ── Always in view: who asks ──
        ColumnLayout {
            id: headCol
            Layout.fillWidth: true
            spacing: sheet.gap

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
        }

        // ── Before anything is proved: the facts, scrolling when the window is short ──
        Item {
            id: bodyBox
            objectName: "proofSheetBody"
            visible: sheet.asking
            Layout.fillWidth: true
            Layout.preferredHeight: visible ? Math.min(bodyCol.implicitHeight, sheet.bodyRoom) : 0
            clip: true

            Flickable {
                id: bodyFlick
                anchors.fill: parent
                contentWidth: width
                contentHeight: bodyCol.implicitHeight
                interactive: contentHeight > height + 1
                boundsBehavior: Flickable.StopAtBounds

                ColumnLayout {
                    id: bodyCol
                    width: bodyFlick.width - (bodyFlick.interactive ? 14 : 0)
                    spacing: sheet.gap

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
                }
            }

            // Where the facts are: a thin bar on the right while they scroll.
            Rectangle {
                visible: bodyFlick.interactive
                anchors.right: parent.right
                width: 4
                radius: 2
                color: look.line
                y: bodyFlick.visibleArea.yPosition * bodyBox.height
                height: Math.max(24, bodyFlick.visibleArea.heightRatio * bodyBox.height)
            }

            // More below: the last line fades out.
            Rectangle {
                visible: sheet.moreBelow
                anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
                height: 28
                gradient: Gradient {
                    GradientStop { position: 0.0; color: "transparent" }
                    GradientStop { position: 1.0; color: look.card }
                }
            }
        }

        Text {
            id: moreCue
            textFormat: Text.PlainText
            visible: sheet.asking && sheet.moreBelow
            Layout.fillWidth: true
            text: "More below · scroll to read it all"
            color: look.dim
            font.family: look.sans
            font.pixelSize: look.px(13)
            wrapMode: Text.Wrap
        }

        // ── Always in view: what to press, and what happened ──
        ColumnLayout {
            id: footCol
            Layout.fillWidth: true
            spacing: sheet.gap

            ColumnLayout {
                visible: sheet.asking
                Layout.fillWidth: true
                spacing: sheet.gap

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
                        objectName: "proofSheetApprove"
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
                        objectName: "proofSheetNotNow"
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
                    strong: sheet.ended && !topupAction.visible
                    label: "Back to " + sheet.appName
                    width: Math.min(implicitWidth, parent.width)
                    onPressed: sheet.back()
                }
                Action {
                    id: topupAction
                    look: sheet.look
                    // What the line above says to press (0.10.8).
                    strong: true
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
}
