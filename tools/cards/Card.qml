// SPDX-License-Identifier: MIT OR Apache-2.0
// Offscreen 1200x630 Logos Pioneers room entry card renderer.
// Pure QtQuick + QtQuick.Window only (no QtQuick.Effects, no shaders, no extra Qt modules).
// All dynamic text is strictly plain data (`textFormat: Text.PlainText`).

import QtQuick
import QtQuick.Window

Window {
    id: win
    width: 1200
    height: 630
    visible: true
    color: "#070c08"

    property var cardData: ({})
    property string numberText: "#0000"
    property string displayName: ""
    property string blockText: ""
    property string noteText: ""
    property bool isFirstLine: false
    property string firstLineLabel: "FIRST LINE"
    property string footerText: "Logos Pioneers · LEZ testnet"
    property string artPath: ""
    property string outPath: ""
    property bool captured: false

    function loadJsonFile(path) {
        var xhr = new XMLHttpRequest()
        xhr.open("GET", "file://" + path, false)
        xhr.send()
        if (!xhr.responseText || xhr.responseText.length === 0) {
            throw new Error("Empty JSON payload at " + path)
        }
        return JSON.parse(xhr.responseText)
    }

    function captureNow() {
        if (captured) return
        captured = true
        cardRoot.grabToImage(function(result) {
            var ok = result.saveToFile(win.outPath)
            if (!ok) {
                console.error("Card.qml: saveToFile failed for " + win.outPath)
                Qt.exit(2)
                return
            }
            Qt.quit()
        })
    }

    Component.onCompleted: {
        try {
            var args = Qt.application.arguments
            var jsonPath = ""
            for (var i = 1; i < args.length; i++) {
                var a = String(args[i] || "")
                if (a !== "--" && a.indexOf(".qml") < 0 && a.indexOf("-") !== 0) {
                    jsonPath = a
                }
            }
            if (jsonPath === "") {
                jsonPath = String(args[args.length - 1] || "")
            }
            var data = loadJsonFile(jsonPath)
            win.cardData = data
            win.numberText = String(data.numberText || "#0000")
            win.displayName = String(data.displayName || "")
            win.blockText = String(data.blockText || "")
            win.noteText = String(data.note || "")
            win.isFirstLine = data.firstLine === true
            win.firstLineLabel = String(data.firstLineLabel || "FIRST LINE")
            win.footerText = String(data.footer || "Logos Pioneers · LEZ testnet")
            win.artPath = String(data.artPath || "")
            win.outPath = String(data.outPath || "")
            if (win.outPath === "") {
                throw new Error("Missing outPath in card JSON")
            }
            if (win.artPath !== "") {
                artImage.source = "file://" + win.artPath
            }
            captureTimer.start()
        } catch (err) {
            console.error("Card.qml: " + String(err))
            Qt.exit(1)
        }
    }

    Rectangle {
        id: cardRoot
        width: 1200
        height: 630
        color: "#070c08"
        clip: true

        // Subtle CRT phosphor top glow (pure QtQuick Gradient, zero shaders)
        Rectangle {
            anchors.fill: parent
            gradient: Gradient {
                GradientStop { position: 0.0; color: "#1c4af626" }
                GradientStop { position: 0.42; color: "#00000000" }
                GradientStop { position: 1.0; color: "#22000000" }
            }
        }

        // Subtle horizontal CRT scanlines
        Repeater {
            model: 158
            delegate: Rectangle {
                x: 0
                y: index * 4
                width: 1200
                height: 1
                color: "#18000000"
            }
        }

        // Outer terminal frame
        Rectangle {
            x: 24
            y: 24
            width: 1152
            height: 582
            radius: 10
            color: "#09110b"
            border.width: 2
            border.color: "#225c2d"

            // Top header bar
            Text {
                x: 34
                y: 28
                textFormat: Text.PlainText
                text: "> THE ROOM // LOGOS PIONEERS"
                color: "#4af626"
                font.family: "Menlo"
                font.pixelSize: 20
                font.weight: Font.Bold
                font.letterSpacing: 1.5
            }

            // FIRST LINE mark (#1-#111 only)
            Rectangle {
                visible: win.isFirstLine
                anchors.right: parent.right
                anchors.rightMargin: 34
                y: 22
                width: firstLineText.implicitWidth + 28
                height: 36
                radius: 4
                color: "#123819"
                border.width: 2
                border.color: "#39e75f"

                Text {
                    id: firstLineText
                    anchors.centerIn: parent
                    textFormat: Text.PlainText
                    text: win.firstLineLabel
                    color: "#4af626"
                    font.family: "Menlo"
                    font.pixelSize: 18
                    font.weight: Font.Bold
                    font.letterSpacing: 1.4
                }
            }

            // Top divider
            Rectangle {
                x: 34
                y: 72
                width: 1084
                height: 1
                color: "#1a4222"
            }

            // Left column: big #0112, name/address, block height, note
            Item {
                x: 34
                y: 92
                width: 816
                height: 410

                // Big Pioneer number
                Text {
                    id: bigNumber
                    x: 0
                    y: 0
                    width: parent.width
                    textFormat: Text.PlainText
                    text: win.numberText
                    color: "#4af626"
                    font.family: "Menlo"
                    font.pixelSize: 96
                    font.weight: Font.Bold
                    font.letterSpacing: 2.0
                }

                // Bare LNS name or short address (plain text)
                Text {
                    id: nameLine
                    x: 2
                    y: 116
                    width: parent.width
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    text: win.displayName
                    color: "#d7ffdc"
                    font.family: "Menlo"
                    font.pixelSize: 40
                    font.weight: Font.DemiBold
                }

                // Block height
                Text {
                    id: blockLine
                    x: 2
                    y: 174
                    width: parent.width
                    textFormat: Text.PlainText
                    text: win.blockText
                    color: "#5da86a"
                    font.family: "Menlo"
                    font.pixelSize: 22
                    font.letterSpacing: 0.6
                }

                // Note panel (visible when note is non-empty)
                Rectangle {
                    visible: win.noteText !== ""
                    x: 0
                    y: 224
                    width: parent.width
                    height: 176
                    radius: 6
                    color: "#0c170f"
                    border.width: 1
                    border.color: "#1c4a26"
                    clip: true

                    // Accent bar on the left of the note
                    Rectangle {
                        x: 0
                        y: 0
                        width: 4
                        height: parent.height
                        color: "#39e75f"
                    }

                    Text {
                        x: 22
                        y: 18
                        width: parent.width - 42
                        height: parent.height - 32
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        maximumLineCount: 4
                        elide: Text.ElideRight
                        lineHeight: 1.32
                        text: win.noteText
                        color: "#a8f7b0"
                        font.family: "Menlo"
                        font.pixelSize: 25
                    }
                }

                // Clean terminal marker when entry has no note
                Text {
                    visible: win.noteText === ""
                    x: 2
                    y: 244
                    width: parent.width
                    textFormat: Text.PlainText
                    text: "> SIGNED THE WALL"
                    color: "#2e6b3a"
                    font.family: "Menlo"
                    font.pixelSize: 22
                    font.letterSpacing: 1.2
                }
            }

            // Right column: small Logos Pioneers art from committed fixtures
            Rectangle {
                x: 882
                y: 102
                width: 236
                height: 274
                radius: 6
                color: "#0b140d"
                border.width: 1
                border.color: "#2a6e37"

                Image {
                    id: artImage
                    x: 14
                    y: 14
                    width: 208
                    height: 208
                    fillMode: Image.PreserveAspectFit
                    smooth: false
                    asynchronous: false
                }

                Text {
                    x: 14
                    y: 234
                    width: 208
                    horizontalAlignment: Text.AlignHCenter
                    textFormat: Text.PlainText
                    text: "LP-0001 PIONEER"
                    color: "#5da86a"
                    font.family: "Menlo"
                    font.pixelSize: 15
                    font.weight: Font.DemiBold
                    font.letterSpacing: 1.1
                }
            }

            // Bottom divider
            Rectangle {
                x: 34
                y: 516
                width: 1084
                height: 1
                color: "#1a4222"
            }

            // Bottom footer bar
            Text {
                x: 34
                y: 534
                textFormat: Text.PlainText
                text: win.footerText
                color: "#5da86a"
                font.family: "Menlo"
                font.pixelSize: 19
            }

            Text {
                anchors.right: parent.right
                anchors.rightMargin: 34
                y: 534
                textFormat: Text.PlainText
                text: "> ACCESS GRANTED"
                color: "#39e75f"
                font.family: "Menlo"
                font.pixelSize: 18
                font.weight: Font.Bold
                font.letterSpacing: 1.2
            }
        }
    }

    Timer {
        id: captureTimer
        interval: 120
        running: false
        repeat: false
        onTriggered: win.captureNow()
    }
}
