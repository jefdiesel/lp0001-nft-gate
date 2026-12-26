// SPDX-License-Identifier: MIT OR Apache-2.0
// Members gate (LP-0001) for a Basecamp ui_qml app: asks the person's wallet for a private
// proof that they hold an NFT of a collection, and checks it with this app's own chain reads.
// Everything it does is in gate.mjs; this file gives it Basecamp's bridge, timers and the
// app's backend. Copy this folder into your app's qml/gate/ unchanged, then:
//
//     import "gate"
//     MembersGate {
//         id: gate
//         app: "my_club_ui"                 // must equal "name" in metadata.json
//         purpose: "Open the members' lounge"
//         ttl: "1h"                         // "1h", "6h" or "24h"
//         remember: true                    // keep the pass until it ends
//         onPassed: function(p) { root.pass = p }
//         onEnded: root.pass = null         // ended, or replaced by a newer proof
//     }
//     Label { text: gate.words }
//     Button { text: "Prove I hold a Logos Pioneers NFT"; onClicked: gate.prove()
//              enabled: gate.state === "ready" || gate.state === "needs_prover" || gate.state === "failed" }
//     Component.onCompleted: gate.check()
//
// The app's backend (`logos.module(app)`) gives rpc(method, paramsJson), nonce(),
// keep(key, value) and recall(key); see README.md.

import QtQuick
import "gate.mjs" as Gate

QtObject {
    id: gate

    // ── Set by the app ──
    /// This app's module name: metadata.json "name". The wallet binds the proof to it.
    property string app: ""
    /// The collection's definition id; empty means Logos Pioneers.
    property string collection: ""
    /// Why the app asks, shown on the wallet's sheet (1 to 120 characters).
    property string purpose: ""
    /// How long a pass lasts: "1h", "6h" or "24h".
    property string ttl: "1h"
    /// Keep the pass until it ends; check() checks it again when the app opens.
    property bool remember: false
    /// Practice mode: a pretend wallet and chain, no real proof. practiceAs picks the path
    /// (Gate.SCENARIOS: "approve", "reject", "replaced", ...).
    property bool practice: false
    property string practiceAs: "approve"
    /// Basecamp's bridge and this app's backend; the defaults are right inside Basecamp.
    property var bridge: typeof logos !== "undefined" ? logos : null
    property var backend: null

    // ── Read by the app ──
    /// checking, no_wallet, needs_prover, wrong_network, unsupported, ready (check),
    /// then asking, proving, valid or failed (prove).
    property string state: "checking"
    /// One plain sentence for the person.
    property string words: ""
    /// The last code (Gate.CODES), "" while a request is open.
    property string code: ""
    /// While proving: awaiting-approval, checking, proving, sending, waiting-for-block, verifying.
    property string stage: ""
    property int elapsed: 0
    /// The pass held, or null.
    property var pass: null
    /// The wallet's name ("Logos Pioneers Wallet").
    property string walletName: ""
    readonly property string version: Gate.VERSION

    /// A pass arrived and checked out (or a kept one did, on check()).
    signal passed(var pass)
    /// prove() ended without a pass: code and plain words.
    signal failed(string code, string words)
    /// The pass held ended: EXPIRED, REPLACED, ...
    signal ended(string code, string words)

    property var core: null
    property Component oneShot: Component {
        Timer {
            property var then: null
            onTriggered: { var f = then; then = null; destroy(); if (f) f() }
        }
    }

    function sdk() {
        if (core) return core
        core = Gate.create({
            app: gate.app,
            collection: gate.collection,
            purpose: gate.purpose,
            ttl: gate.ttl,
            remember: gate.remember,
            practice: gate.practice ? gate.practiceAs : "",
            bridge: gate.bridge,
            backend: gate.backend,
            later: function(f, ms) {
                var t = gate.oneShot.createObject(gate, { interval: Math.max(1, Math.min(2147483647, Math.floor(ms))) })
                t.then = f
                t.start()
            },
            changed: function(g) {
                gate.state = g.state
                gate.words = g.words
                gate.code = g.code
                gate.stage = g.stage
                gate.elapsed = g.elapsed
                gate.pass = g.pass
                gate.walletName = g.walletName
            },
            onPassed: function(p) { gate.passed(p) },
            onFailed: function(e) { gate.failed(e.code, e.words) },
            onEnded: function(e) { gate.ended(e.code, e.words) }
        })
        return core
    }

    function reset() {
        if (core) core.stop()
        core = null
    }
    onAppChanged: reset()
    onCollectionChanged: reset()
    onPracticeChanged: reset()
    onPracticeAsChanged: reset()
    onRememberChanged: reset()
    onBridgeChanged: reset()
    onBackendChanged: reset()

    /// Find a wallet (no account access is asked for), and check a kept pass.
    function check() { return sdk().check(null) }
    /// Ask the wallet, follow it, and check the proof before `passed`.
    function prove() { return sdk().prove({ purpose: gate.purpose, ttl: gate.ttl }, null) }
    /// Check a saved pass again: done({valid, code, words, validUntil}).
    function verify(p, done) { sdk().verify(p, done) }
    /// Withdraw a request not yet approved.
    function cancel() { return sdk().cancel(null) }
    /// Drop the pass held.
    function forget() { sdk().forget() }
    /// Plain words for a code.
    function wordsFor(c) { return sdk().wordsFor(c) }
}
