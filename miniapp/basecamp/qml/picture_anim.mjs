// SPDX-License-Identifier: MIT OR Apache-2.0
// Animated pictures (0.8.2). The core decodes an animated GIF in Rust and sends its frames as one
// atlas PNG on a grid (`anim` in a cid_pixels reply). Here: that reply checked again, the sandbox
// image URL for it (Basecamp's SandboxImages: the only way a picture reaches a QML Image), and the
// geometry and timing a picture box uses to show one frame at a time, never smoothed.

export var MIN_DELAY_MS = 40
export var MAX_DELAY_MS = 600000
export var MAX_FRAMES = 48
export var MAX_FRAME_SIDE = 512
export var ATLAS_MAX_SIDE = 4096
// SandboxImages takes a data URL of up to 6 MB of PNG.
export var ATLAS_MAX_URL_CHARS = 8 * 1024 * 1024
export var SANDBOX_PREFIX = "image://sandbox-media/"
var PNG_URL_PREFIX = "data:image/png;base64,"

function wholeIn(v, lo, hi) {
    var n = Number(v)
    return Math.floor(n) === n && n >= lo && n <= hi ? n : -1
}

// The `anim` of a picture reply as the boxes use it, or null when there is none or it fails a
// check: {key, dataUrl, cols, rows, frameWidth, frameHeight, atlasWidth, atlasHeight, frames,
// delays (ms, at least 40 each), total (ms)}. `key` names it for the sandbox registry
// (picture address and size, e.g. "cid://…#3@thumb").
export function animFrom(val, key) {
    var a = val && typeof val === "object" ? val.anim : null
    if (!a || typeof a !== "object") return null
    var url = typeof a.atlas === "string" ? a.atlas : ""
    if (url.indexOf(PNG_URL_PREFIX) !== 0 || url.length <= PNG_URL_PREFIX.length || url.length > ATLAS_MAX_URL_CHARS) return null
    var cols = wholeIn(a.cols, 1, 64)
    var rows = wholeIn(a.rows, 1, 64)
    var fw = wholeIn(a.frame_width, 1, MAX_FRAME_SIDE)
    var fh = wholeIn(a.frame_height, 1, MAX_FRAME_SIDE)
    var frames = wholeIn(a.frames, 2, MAX_FRAMES)
    if (cols < 0 || rows < 0 || fw < 0 || fh < 0 || frames < 0) return null
    if (frames > cols * rows || cols * fw > ATLAS_MAX_SIDE || rows * fh > ATLAS_MAX_SIDE) return null
    if (Number(a.atlas_width) !== cols * fw || Number(a.atlas_height) !== rows * fh) return null
    if (!Array.isArray(a.delays_ms) || a.delays_ms.length !== frames) return null
    var delays = []
    var total = 0
    for (var i = 0; i < frames; i++) {
        var d = Math.floor(Number(a.delays_ms[i]))
        if (!(d >= 0)) return null
        d = Math.max(MIN_DELAY_MS, Math.min(MAX_DELAY_MS, d))
        delays.push(d)
        total += d
    }
    return { key: String(key || ""), dataUrl: url, cols: cols, rows: rows, frameWidth: fw, frameHeight: fh,
        atlasWidth: cols * fw, atlasHeight: rows * fh, frames: frames, delays: delays, total: total }
}

// Frame `i`'s delay (ms) and the frame after it (loops forever).
export function delayOf(anim, i) {
    if (!anim || !anim.delays || anim.delays.length === 0) return 1000
    var n = Math.floor(Number(i) || 0)
    return anim.delays[((n % anim.delays.length) + anim.delays.length) % anim.delays.length]
}

export function nextFrame(anim, i) {
    if (!anim || !(anim.frames > 0)) return 0
    return (Math.floor(Number(i) || 0) + 1) % anim.frames
}

// Frame `i`'s cell in the atlas: {col, row}.
export function cellOf(anim, i) {
    var n = anim && anim.frames > 0 ? ((Math.floor(Number(i) || 0) % anim.frames) + anim.frames) % anim.frames : 0
    var cols = anim && anim.cols > 0 ? anim.cols : 1
    return { col: n % cols, row: Math.floor(n / cols) }
}

// How a frame of `fw × fh` shows in a box of `boxW × boxH`, in whole pixels: its drawn size and
// where its top-left corner sits in the box. `crop` fills the box (centred, the overflow cut off);
// otherwise it fits inside, by whole steps (1×, 2×… or ½, ⅓…) so pixel art stays sharp. A
// crop's scale is whole too whenever the box allows it (120 px for a 40 px picture is exactly 3×).
export function frameLayout(fw, fh, boxW, boxH, crop) {
    var w = Math.max(1, Number(fw) || 1)
    var h = Math.max(1, Number(fh) || 1)
    var bw = Math.max(0, Math.floor(Number(boxW) || 0))
    var bh = Math.max(0, Math.floor(Number(boxH) || 0))
    var scale
    if (crop === true) {
        scale = Math.max(bw / w, bh / h)
    } else {
        var fit = Math.min(bw / w, bh / h)
        scale = fit >= 1 ? Math.floor(fit) : 1 / Math.ceil(1 / Math.max(fit, 1e-6))
    }
    var dw = Math.max(1, Math.round(w * scale))
    var dh = Math.max(1, Math.round(h * scale))
    return { scale: scale, dispW: dw, dispH: dh, x: Math.floor((bw - dw) / 2), y: Math.floor((bh - dh) / 2) }
}

// Where the atlas Image sits (and its size) to show frame `i` through the box.
export function atlasPlacement(anim, layout, i) {
    if (!anim || !layout) return { x: 0, y: 0, width: 0, height: 0 }
    var c = cellOf(anim, i)
    return { x: layout.x - c.col * layout.dispW, y: layout.y - c.row * layout.dispH,
        width: anim.cols * layout.dispW, height: anim.rows * layout.dispH }
}

// The part of the box frame `i` shows in (the frame's rectangle cut to the box): the atlas is
// clipped to it, so a frame smaller than its box never shows the frames beside it.
export function frameWindow(layout, boxW, boxH) {
    if (!layout) return { x: 0, y: 0, width: 0, height: 0 }
    var bw = Math.max(0, Math.floor(Number(boxW) || 0))
    var bh = Math.max(0, Math.floor(Number(boxH) || 0))
    var x = Math.max(0, layout.x)
    var y = Math.max(0, layout.y)
    return { x: x, y: y, width: Math.max(0, Math.min(bw, layout.x + layout.dispW) - x),
        height: Math.max(0, Math.min(bh, layout.y + layout.dispH) - y) }
}

// Basecamp's image API when there is one: `host` (a stand-in the render harness passes) or the
// SandboxImages object Basecamp 0.4.1+ gives each app. Null otherwise.
export function sandboxApi(host, global) {
    var api = host || global || null
    return api && typeof api.sourceFor === "function" && typeof api.release === "function" ? api : null
}

// The image URL SandboxImages gives for an atlas data URL: only an image://sandbox-media/ URL is
// taken from Basecamp (anything else: "", the still shows). `anyUrl`: the render harness's
// stand-in, whose URL is the data URL itself (plain qml, no sandbox).
export function sandboxSource(api, dataUrl, anyUrl) {
    if (!api || typeof dataUrl !== "string" || dataUrl.indexOf(PNG_URL_PREFIX) !== 0) return ""
    var url = ""
    try {
        url = String(api.sourceFor(dataUrl) || "")
    } catch (e) {
        url = ""
    }
    if (url.indexOf(SANDBOX_PREFIX) === 0) return url
    return anyUrl === true && url === dataUrl ? url : ""
}

// A registry of the atlas URLs the boxes hold (a Map: key → {url, count}). `retain` gives the
// URL for `key` (asking SandboxImages the first time), `release` frees it when the last box lets
// go. Only boxes on or near the screen hold one, so few atlases are decoded at once.
export function createRegistry() {
    return new Map()
}

export function retain(reg, key, makeUrl) {
    var k = String(key || "")
    if (!reg || k === "") return ""
    var e = reg.get(k)
    if (e) {
        e.count += 1
        return e.url
    }
    var url = String(makeUrl() || "")
    if (url === "") return ""
    reg.set(k, { url: url, count: 1 })
    return url
}

export function release(reg, key, freeUrl) {
    var k = String(key || "")
    if (!reg || k === "") return false
    var e = reg.get(k)
    if (!e) return false
    e.count -= 1
    if (e.count > 0) return false
    reg.delete(k)
    if (typeof freeUrl === "function") freeUrl(e.url)
    return true
}

// The side of a square box (less its margins) that shows a picture's pixel art at the largest
// whole multiple that fits in `avail` px: an animated picture's frames, or a still of 128 px a
// side or less (a 40 px picture: 480 = 12× at full width, 320 = 8× when narrow). 0 for any other
// picture, or when not even 1× fits.
export function wholeMultipleSide(pixels, avail) {
    if (!pixels || typeof pixels !== "object") return 0
    var a = pixels.anim
    var w = a ? Number(a.frameWidth) : Number(pixels.width)
    var h = a ? Number(a.frameHeight) : Number(pixels.height)
    if (!a && !isSmallPicture(w, h)) return 0
    var longest = Math.max(Number(w) || 0, Number(h) || 0)
    if (!(longest > 0)) return 0
    var k = Math.floor(Math.max(0, Number(avail) || 0) / longest)
    return k >= 1 ? k * longest : 0
}

// Whether a still of `w × h` is small enough to be pixel art: drawn crisp (whole steps,
// nearest-neighbour) instead of smoothed, like an animated picture's frames.
export var SMALL_PICTURE_SIDE = 128
export function isSmallPicture(w, h) {
    var a = Number(w) || 0
    var b = Number(h) || 0
    return a > 0 && b > 0 && Math.max(a, b) <= SMALL_PICTURE_SIDE
}
