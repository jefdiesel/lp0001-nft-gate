// SPDX-License-Identifier: MIT OR Apache-2.0
// One frame of an animated picture (0.8.2). The core decodes the GIF in Rust and sends every frame
// on a grid in one atlas PNG; this clipped box shows one cell of it, moving the atlas one cell per
// frame on the frame's own delay. Never smoothed or mipmapped: pixel art stays sharp. The atlas
// comes only through Basecamp's SandboxImages (`atlasSource`, set by the picture box).
import QtQuick
import "picture_anim.mjs" as PicAnim

Item {
    id: animBox
    objectName: "picAnim"

    // The checked `anim` (PicAnim.animFrom), or null.
    property var anim: null
    // Fill the box (centred, cropped) or fit inside it by whole steps.
    property bool crop: false
    // The atlas's sandbox image URL ("" until the box holds one).
    property string atlasSource: ""
    // Whether the frames may move now: on screen, the tab and the window shown.
    property bool running: false
    property int frame: 0

    readonly property bool ready: anim !== null && atlasSource !== "" && atlasImage.status === Image.Ready
    readonly property bool playing: ready && running && anim.frames > 1
    readonly property var layout: anim !== null ? PicAnim.frameLayout(anim.frameWidth, anim.frameHeight, width, height, crop) : null
    readonly property var placement: PicAnim.atlasPlacement(anim, layout, frame)
    // The frame's own rectangle in the box: the atlas is clipped to it (never the frames beside it).
    readonly property var frameRect: PicAnim.frameWindow(layout, width, height)

    visible: ready
    onAnimChanged: frame = 0

    Item {
        x: animBox.frameRect.x
        y: animBox.frameRect.y
        width: animBox.frameRect.width
        height: animBox.frameRect.height
        clip: true

        Image {
            id: atlasImage
            source: animBox.atlasSource
            x: animBox.placement.x - animBox.frameRect.x
            y: animBox.placement.y - animBox.frameRect.y
            width: animBox.placement.width
            height: animBox.placement.height
            // The atlas at its own size (never decoded smaller), stretched nearest-neighbour.
            sourceSize: animBox.anim !== null ? Qt.size(animBox.anim.atlasWidth, animBox.anim.atlasHeight) : Qt.size(0, 0)
            fillMode: Image.Stretch
            smooth: false
            mipmap: false
            asynchronous: true
            cache: true
        }
    }

    Timer {
        interval: PicAnim.delayOf(animBox.anim, animBox.frame)
        running: animBox.playing
        repeat: true
        onTriggered: animBox.frame = PicAnim.nextFrame(animBox.anim, animBox.frame)
    }
}
