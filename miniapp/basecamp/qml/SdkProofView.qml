// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (LP-0001): Basecamp QML view.
// Works with zero account access: calls only get_config and the membership-proof methods of
// Names Wallet (`provider_proof.rs` contract). Never connects to or reads user accounts or balances.
// Checks returned off-chain proofs itself over the network RPC via verify.mjs (QML-safe JS + XHR).
// Styled with the Names Wallet / Vest kit (./kit): left-aligned column next to Basecamp's menu,
// at most 680 px wide, readable type, one strong action, immediate feedback on every press.

import QtQuick
import QtQuick.Layouts
import Logos.Theme
import "NamesWalletSDK.mjs" as SDK
import "logic.mjs" as Logic
import "networks.mjs" as Networks
import "verify.mjs" as Verify
import "kit"

Item {
    id: root
    property Look look: Look {}

    // ── Wallet: find the wallet and read its config only (no account access) ────────
    // The wallet binds an off-chain proof to the calling app's Basecamp module name (the audience):
    // inside this package that is metadata.json's `name`, logos_pioneers. This view is kept as the
    // reference off-chain proof flow; Main.qml doesn't load it.
    NamesWallet {
        id: wallet
        app: "logos_pioneers"
        bridge: typeof logos !== "undefined" ? logos : null
        onUpdated: if (wallet.status === "choose") root.checkingWallet = false
        Component.onCompleted: root.initWallet(false)
    }

    property var activeNetwork: null
    property bool configLoaded: false
    property string walletZoneLabel: ""
    property string collectionOverride: ""
    property string consumerOverride: ""
    property string submissionIdOverride: ""
    readonly property var resolved: Networks.resolveConfig(activeNetwork, {
        collection: collectionOverride,
        consumer: consumerOverride,
        submissionId: submissionIdOverride
    })
    readonly property var artTargetConfig: configLoaded
        ? resolved
        : Networks.resolveConfig(Networks.NETWORKS[Networks.DEFAULT_NETWORK], {
            collection: collectionOverride
        })

    // ── Collection art state (verified RGBA pixels from logos_pioneers_core.art_pixels) ──
    property string artState: "loading"   // loading | ready | error
    property var artPixels: null
    property string artError: ""
    property string artSource: ""         // "chain" | "pinned" | ""
    property string artSourceLabel: ""
    property string artCidLoaded: ""
    property string artProgram: ""
    property string artMetaLine: ""
    property string artCollectionName: ""
    property string artCollectionUri: ""
    property string artLoadKey: ""
    property real artLoadSeq: 0

    onCollectionOverrideChanged: {
        var trimmed = collectionOverride.trim()
        if (trimmed === "" || Networks.isBase58Id(trimmed)) {
            refreshArt(false)
        }
    }

    Component.onCompleted: refreshArt(false)

    // ── Request, nonce & verification state (all ms timestamps use `real`) ──────────
    property var nonceGen: null
    property var activeRequest: null
    property string requestId: ""
    property string activeMode: ""        // "offchain" | "onchain" | ""
    property string statusKind: ""        // "" | preparing | waiting | checking | proving | sending | sent | verifying | valid | unverified | refused
    property string statusBadge: ""
    property string stage: ""
    property string statusReadWarning: ""
    property string nonce: ""
    property bool busy: false
    property bool verifying: false
    property bool provingBegan: false
    property bool checkingWallet: false
    property bool walletFeedbackPending: false
    property bool cancelling: false
    property bool canCancel: false
    property real ttlMs: 3600000
    property real startedAtMs: 0
    property real phaseAnchorMs: 0
    property real elapsedSeconds: 0
    property var lastProof: null
    property var lastVerdict: null

    readonly property bool hasBridge: typeof logos !== "undefined" && (!!logos.callModuleAsync || !!logos.callModule)
    readonly property bool bridgeReady: hasBridge && !!wallet.current && wallet.status !== "missing" && wallet.status !== "none" && wallet.status !== "choose"
    readonly property bool networkReady: configLoaded && resolved.known && resolved.nftProgramValid
    readonly property bool requestActive: poll.running || busy || verifying
    readonly property bool proofChecked: (statusKind === "valid" || (statusKind === "refused" && lastVerdict !== null)) && lastProof !== null
    readonly property bool proofReturned: (proofChecked || statusKind === "unverified") && lastProof !== null
    readonly property string walletLabel: wallet.current && wallet.current.display_name ? wallet.current.display_name : "Names Wallet"
    readonly property string collectionLabel: resolved.collectionName !== "" ? resolved.collectionName : (resolved.collection !== "" ? Logic.shortId(resolved.collection) : "")
    readonly property var passInfo: proofReturned
        ? Logic.describePass(
            lastProof,
            activeRequest && activeRequest.collectionLabel ? activeRequest.collectionLabel : collectionLabel,
            lastVerdict,
            activeRequest && activeRequest.rpc ? activeRequest.rpc : resolved.rpc
        )
        : null

    // ── Guide state ─────────────────────────────────────────────────────────────────
    property bool guideOpen: true
    property bool guideDone: false
    readonly property bool showGuide: guideOpen || !guideDone
    readonly property int step: Logic.doorStep({
        proofChecked: proofChecked,
        proofReturned: proofReturned,
        waiting: poll.running,
        busy: busy,
        verifying: verifying
    })

    function ensureNonceGen() {
        if (!nonceGen) {
            nonceGen = Verify.createNonceGenerator()
        }
        return nonceGen
    }

    function nextNonce() {
        return ensureNonceGen().next()
    }

    function refreshArt(force) {
        if (configLoaded && !resolved.known) {
            artLoadSeq += 1
            artLoadKey = "unknown"
            artState = "error"
            artPixels = null
            artSource = ""
            artSourceLabel = "Network not set up"
            artCidLoaded = ""
            artProgram = ""
            artMetaLine = ""
            artCollectionName = ""
            artCollectionUri = ""
            artError = "Collection art is not loaded because this network is not set up yet."
            return
        }
        var cfg = artTargetConfig
        if (!cfg || !cfg.rpc) {
            artLoadSeq += 1
            artLoadKey = ""
            artState = "error"
            artPixels = null
            artSource = ""
            artSourceLabel = "No RPC configured"
            artError = "No LEZ RPC URL is configured for this network."
            return
        }
        var key = cfg.rpc + "|" + cfg.nftProgram + "|" + cfg.collection + "|" + cfg.artCid
        if (!force && key === artLoadKey && (artState === "loading" || artState === "ready")) {
            return
        }
        artLoadKey = key
        artLoadSeq += 1
        var seq = artLoadSeq
        artState = "loading"
        artPixels = null
        artError = ""
        artSource = ""
        artSourceLabel = ""
        artCidLoaded = ""
        artProgram = ""
        artMetaLine = ""
        artCollectionName = ""
        artCollectionUri = ""

        if (!hasBridge) {
            artState = "error"
            artError = "Open this app in Basecamp to load collection art."
            return
        }
        var finishArt = function(raw) {
            if (seq !== root.artLoadSeq) return
            var rep = SDK.reply(raw)
            if (rep.ok && rep.value && typeof rep.value.rgba_b64 === "string") {
                var w = Number(rep.value.width || 0)
                var h = Number(rep.value.height || 0)
                var bytes = null
                try { bytes = Verify.b64decode(rep.value.rgba_b64) } catch (eB64) { bytes = null }
                if (w > 0 && h > 0 && bytes && bytes.length === w * h * 4) {
                    root.artSource = rep.value.source ? String(rep.value.source) : ""
                    root.artSourceLabel = rep.value.source_label ? String(rep.value.source_label) : ""
                    root.artCidLoaded = rep.value.cid ? String(rep.value.cid) : ""
                    root.artMetaLine = (rep.value.mime || "image/png") + " · " + w + "x" + h
                        + (rep.value.sha256 ? (" · sha256 " + Logic.shortId(String(rep.value.sha256))) : "")
                    root.artPixels = { width: w, height: h, bytes: bytes }
                    root.artError = ""
                    root.artState = "ready"
                    return
                }
            }
            root.artPixels = null
            root.artMetaLine = ""
            root.artError = (rep && rep.error) ? String(rep.error) : "Could not load the collection art from LEZ."
            root.artState = "error"
        }
        if (logos.callModuleAsync) {
            logos.callModuleAsync("logos_pioneers_core", "art_pixels", ["320"], finishArt, 30000)
        } else if (logos.callModule) {
            Qt.callLater(function() {
                var raw = ""
                try { raw = logos.callModule("logos_pioneers_core", "art_pixels", ["320"]) } catch (e) { raw = "" }
                finishArt(raw)
            })
        }
    }

    function initWallet(fromUser) {
        if (!hasBridge) return
        checkingWallet = true
        if (fromUser) walletFeedbackPending = true
        wallet.getWallet(function(w) {
            if (!w) {
                checkingWallet = false
                configLoaded = false
                activeNetwork = null
                walletZoneLabel = ""
                if (walletFeedbackPending) {
                    walletFeedbackPending = false
                    statusKind = "refused"
                    statusBadge = "Refused"
                    stage = "Not done: " + (wallet.problem !== "" ? wallet.problem : "Names Wallet is not installed.")
                }
                return
            }
            wallet.call("get_config", [], function(cfg) {
                checkingWallet = false
                configLoaded = true
                wallet.config = cfg
                activeNetwork = Networks.networkFor(cfg)
                walletZoneLabel = Networks.describeUnknownZone(cfg)
                refreshArt(false)
                if (walletFeedbackPending) {
                    walletFeedbackPending = false
                    if (!activeNetwork) {
                        statusKind = "refused"
                        statusBadge = "Network not set up"
                        stage = "This network is not set up in Logos Pioneers yet."
                    } else {
                        statusKind = ""
                        statusBadge = ""
                        stage = root.walletLabel + " is ready."
                    }
                }
            }, function(r) {
                checkingWallet = false
                configLoaded = false
                activeNetwork = null
                walletZoneLabel = ""
                if (walletFeedbackPending) {
                    walletFeedbackPending = false
                    statusKind = "refused"
                    statusBadge = "Refused"
                    stage = "Not done: " + (r && r.error ? r.error : "Names Wallet is not answering.")
                }
            })
        })
    }

    function retryWallet() {
        if (!hasBridge || checkingWallet) return
        activeMode = ""
        statusReadWarning = ""
        statusKind = "preparing"
        statusBadge = "Waiting"
        stage = "Looking for Names Wallet…"
        wallet.forgetWallet()
        initWallet(true)
    }

    function currentSession() {
        return {
            polling: poll.running,
            verifying: verifying,
            needsVerification: false,
            provingBegan: provingBegan,
            statusKind: statusKind,
            statusBadge: statusBadge,
            stage: stage,
            canCancel: canCancel,
            elapsedSeconds: elapsedSeconds,
            lastProof: lastProof,
            lastVerdict: lastVerdict,
            statusReadWarning: statusReadWarning,
            actionsEnabled: !poll.running && !busy && !verifying
        }
    }

    function applySession(next) {
        provingBegan = next.provingBegan
        verifying = next.verifying === true
        statusKind = next.statusKind
        statusBadge = next.statusBadge
        stage = next.stage
        canCancel = next.canCancel
        elapsedSeconds = next.elapsedSeconds
        lastProof = next.lastProof
        lastVerdict = next.lastVerdict || null
        statusReadWarning = next.statusReadWarning
        if (!next.polling) {
            busy = false
            poll.stop()
            clockTick.stop()
        }
        if (next.needsVerification && next.lastProof) {
            verifyReturnedProof(next.lastProof)
        }
    }

    function verifyReturnedProof(proof) {
        var req = activeRequest
        if (!req || req.mode !== "offchain") {
            verifying = false
            return
        }
        verifying = true
        Verify.verifyOffchainOnceXhr({
            rpcUrl: req.rpc,
            pinned: {
                gate: req.gate,
                nftProgram: req.nftProgram,
                collection: req.collection,
                zoneId: req.zoneId
            },
            proof: {
                gate: proof.gate,
                slot: proof.slot
            },
            use: {
                callerIdentity: req.callerIdentity,
                purpose: req.purpose,
                nonce: req.nonce
            },
            nonceStore: ensureNonceGen()
        }, function(res) {
            var verdict = res && res.verdict ? res.verdict : null
            var next = Logic.applyVerificationResult(currentSession(), proof, verdict)
            applySession(next)
        })
    }

    function applyStatus(record) {
        var nowMs = Date.now()
        var nested = record && record.status && typeof record.status === "object" ? record.status : null
        var hasWalletElapsed = nested && nested.state === "proving" && nested.elapsed_seconds !== undefined && nested.elapsed_seconds !== null && !isNaN(Number(nested.elapsed_seconds))
        var fallbackElapsed = 0
        if (hasWalletElapsed) {
            fallbackElapsed = Math.max(0, Math.floor(Number(nested.elapsed_seconds)))
            phaseAnchorMs = nowMs - fallbackElapsed * 1000
        } else if (nested && nested.state === "proving") {
            if (phaseAnchorMs <= 0) phaseAnchorMs = nowMs
            fallbackElapsed = Math.max(0, Math.floor((nowMs - phaseAnchorMs) / 1000))
        } else {
            phaseAnchorMs = 0
            fallbackElapsed = 0
        }
        var next = Logic.applyPollSuccess(currentSession(), record, fallbackElapsed, activeMode === "onchain")
        applySession(next)
    }

    function startRequest(onchain) {
        if (!bridgeReady || !networkReady || busy || poll.running || verifying) return
        busy = true
        verifying = false
        cancelling = false
        provingBegan = false
        statusReadWarning = ""
        activeMode = onchain ? "onchain" : "offchain"
        statusKind = "preparing"
        statusBadge = "Waiting"
        stage = "Preparing…"
        lastProof = null
        lastVerdict = null
        canCancel = false
        elapsedSeconds = 0
        startedAtMs = Date.now()
        phaseAnchorMs = 0
        nonce = nextNonce()

        var purposeText = onchain ? "Sign the members' book" : "Check in this app"
        var reqSnapshot = {
            mode: activeMode,
            callerIdentity: "logos_pioneers",
            purpose: purposeText,
            nonce: nonce,
            rpc: resolved.rpc,
            zoneId: resolved.zoneId,
            gate: resolved.gate,
            nftProgram: resolved.nftProgram,
            collection: resolved.collection,
            collectionLabel: collectionLabel
        }
        activeRequest = reqSnapshot

        var built = Logic.buildProofRequest({
            program: reqSnapshot.nftProgram,
            collection: reqSnapshot.collection,
            purpose: purposeText,
            nonce: nonce,
            ttl: ttlMs,
            onchain: onchain,
            consumer: resolved.consumer,
            submissionId: resolved.submissionId
        })
        if (!built.ok) {
            busy = false
            statusKind = "refused"
            statusBadge = "Refused"
            stage = "Not done: " + built.error
            return
        }

        // No account access: only the membership-proof method is called.
        wallet.call("request_membership_proof", [JSON.stringify(built.body)], function(v) {
            busy = false
            if (!v || !v.request) {
                statusKind = "refused"
                statusBadge = "Refused"
                stage = "Not done: Names Wallet returned no request id. Nothing was sent."
                return
            }
            requestId = String(v.request)
            startedAtMs = Date.now()
            phaseAnchorMs = 0
            provingBegan = false
            statusReadWarning = ""
            statusKind = "waiting"
            statusBadge = "Waiting"
            stage = Logic.progressLine("awaiting-approval", 0)
            canCancel = true
            poll.start()
            clockTick.start()
            wallet.open()
        }, function(r) {
            busy = false
            statusKind = "refused"
            statusBadge = "Refused"
            canCancel = false
            if (r && r.busy) {
                stage = "The wallet is busy. Try again in a moment."
                return
            }
            if (r && r.uncertain) {
                stage = r.error || Logic.UNKNOWN_FAILURE_LINE
                return
            }
            if (r && r.missing) {
                stage = "Not done: " + (r.error || "Names Wallet is not open.")
                return
            }
            var plain = onchain
                ? Logic.onchainRefusalMessage("", r ? r.error : "", { beforeId: true })
                : Logic.plainError("", r ? r.error : "", { beforeId: true })
            stage = plain === Logic.UNKNOWN_FAILURE_LINE ? plain : ("Not done: " + plain)
        })
    }

    function pollOnce(manual) {
        if (!requestId) return
        if (manual) statusReadWarning = ""
        // Quiet mode avoids trapping wallet.status in "missing" on a transient status read error.
        // A failed status read is NOT a failed proof: keep polling and never re-enable actions.
        wallet.call("membership_proof_status", [String(requestId)], function(s) {
            applyStatus(s)
        }, function(r) {
            applySession(Logic.applyPollFailure(currentSession(), r))
        }, { quiet: true })
    }

    function cancelActive() {
        if (!requestId || cancelling) return
        cancelling = true
        statusReadWarning = ""
        wallet.call("cancel_membership_proof", [String(requestId)], function(s) {
            cancelling = false
            applyStatus(s)
        }, function(r) {
            cancelling = false
            if (r && r.busy) {
                statusReadWarning = "Names Wallet is busy. Try cancelling again in a moment."
                return
            }
            if (r && r.error && /can't be cancelled/i.test(String(r.error))) {
                statusReadWarning = "This proof has moved past the stage where it can be cancelled. Still checking its status."
                return
            }
            statusReadWarning = "Could not cancel the request. Still checking its status."
        }, { quiet: true })
    }

    // Status poll runs only while this app is active and in front.
    Timer {
        id: poll
        interval: 5000
        repeat: true
        running: false
        onTriggered: if (Qt.application.state === Qt.ApplicationActive) root.pollOnce(false)
    }

    // Smooth 1-second display tick for elapsed time while proving.
    Timer {
        id: clockTick
        interval: 1000
        repeat: true
        running: false
        onTriggered: {
            if (root.phaseAnchorMs <= 0) return
            if (root.statusKind === "proving") {
                root.elapsedSeconds = Math.max(0, Math.floor((Date.now() - root.phaseAnchorMs) / 1000))
                root.stage = Logic.progressLine("proving", root.elapsedSeconds)
            }
        }
    }

    function finishGuide() {
        guideOpen = false
        guideDone = true
    }

    // ── Screen (left-aligned column next to Basecamp's menu, matching Vest & Names) ──

    Rectangle { anchors.fill: parent; color: look.slate }

    Flickable {
        id: page
        anchors.fill: parent
        contentHeight: column.implicitHeight + 80
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        ColumnLayout {
            id: column
            x: root.width >= 600 ? look.edge : 24
            y: 40
            width: Math.max(0, Math.min(root.width - 2 * x, look.pageWidth))
            spacing: 16

            RowLayout {
                Layout.fillWidth: true
                spacing: 16
                PageHeader {
                    look: root.look
                    title: "Logos Pioneers"
                    sentence: "Prove you hold a Logos Pioneers NFT without showing which NFT or which account."
                    runsOnPrefix: "Runs on"
                    network: root.configLoaded ? root.resolved.networkLabel : "Checking network…"
                    networkDetail: root.configLoaded && root.resolved.known ? (root.walletLabel + " · testnet only") : root.walletLabel
                }
                Link {
                    look: root.look
                    Layout.alignment: Qt.AlignTop
                    text: root.showGuide ? "Hide steps" : "Steps"
                    onPressed: root.showGuide ? root.finishGuide() : root.guideOpen = true
                }
            }

            // ── Collection art (loaded straight from LEZ via ChunkTech CID) ──────────
            Card {
                Heading {
                    text: root.artCollectionName !== ""
                        ? root.artCollectionName
                        : (root.collectionLabel !== "" ? root.collectionLabel : "Collection art")
                }
                Body {
                    visible: root.artState === "loading"
                    text: "Loading the art from LEZ…"
                }
                Rectangle {
                    visible: root.artState === "ready" && root.artPixels !== null
                    Layout.alignment: Qt.AlignLeft
                    Layout.preferredWidth: Math.min(320, Math.max(160, column.width - 36))
                    Layout.preferredHeight: Layout.preferredWidth
                    radius: 6
                    color: look.slate
                    border.width: 1
                    border.color: look.line
                    clip: true

                    Canvas {
                        id: collectionArtCanvas
                        anchors.fill: parent
                        visible: root.artState === "ready" && root.artPixels !== null
                        onVisibleChanged: if (visible) requestPaint()
                        onWidthChanged: if (visible) requestPaint()
                        onHeightChanged: if (visible) requestPaint()
                        Connections {
                            target: root
                            function onArtPixelsChanged() { collectionArtCanvas.requestPaint() }
                        }
                        onPaint: {
                            var ctx = getContext("2d")
                            ctx.reset()
                            var px = root.artPixels
                            if (!px || !px.bytes || px.width <= 0 || px.height <= 0)
                                return
                            var w = px.width, h = px.height, data = px.bytes
                            var scale = Math.min(width / w, height / h)
                            var left = (width - w * scale) / 2, top = (height - h * scale) / 2
                            for (var y = 0; y < h; y++) {
                                var y0 = Math.round(top + y * scale), y1 = Math.round(top + (y + 1) * scale)
                                var x = 0
                                while (x < w) {
                                    var at = (y * w + x) * 4
                                    var run = x + 1
                                    while (run < w && data[at] === data[(y * w + run) * 4]
                                           && data[at + 1] === data[(y * w + run) * 4 + 1]
                                           && data[at + 2] === data[(y * w + run) * 4 + 2]
                                           && data[at + 3] === data[(y * w + run) * 4 + 3])
                                        run++
                                    if (data[at + 3] > 0) {
                                        ctx.fillStyle = "rgba(" + data[at] + "," + data[at + 1] + "," + data[at + 2] + "," + (data[at + 3] / 255) + ")"
                                        var x0 = Math.round(left + x * scale), x1 = Math.round(left + run * scale)
                                        ctx.fillRect(x0, y0, x1 - x0, y1 - y0)
                                    }
                                    x = run
                                }
                            }
                        }
                    }
                }
                Body {
                    visible: root.artState === "ready"
                    text: root.artSource === "chain"
                        ? "Loaded straight from LEZ (collection definition URI)."
                        : "Loaded straight from LEZ (pinned ChunkTech CID)."
                }
                Body {
                    visible: root.artState === "error"
                    text: root.artError !== "" ? root.artError : "Could not load the collection art from LEZ."
                    color: look.alarm
                }
                RowLayout {
                    visible: root.artState === "error" && (!root.configLoaded || root.resolved.known)
                    spacing: 12
                    Link {
                        look: root.look
                        text: "Try loading art again"
                        onPressed: root.refreshArt(true)
                    }
                }
            }

            // ── Wallet / bridge availability (real problems only) ────────────────────
            Card {
                visible: !root.hasBridge || wallet.status === "none" || wallet.status === "missing" || wallet.status === "choose"
                Heading { text: wallet.status === "choose" ? "Choose a wallet" : "Before you start" }
                Body {
                    visible: !root.hasBridge
                    text: "Open this app in Basecamp with Names Wallet installed."
                    color: look.alarm
                }
                Body {
                    visible: root.hasBridge && (wallet.status === "none" || wallet.status === "missing")
                    text: wallet.problem !== "" ? wallet.problem : "Names Wallet is not open. Install or open Names in Basecamp, then try again."
                    color: look.alarm
                }
                RowLayout {
                    visible: root.hasBridge && (wallet.status === "none" || wallet.status === "missing")
                    spacing: 12
                    Action {
                        look: root.look
                        label: "Try again"
                        busyLabel: "Checking…"
                        busy: root.checkingWallet
                        working: root.checkingWallet
                        enabledNow: !root.checkingWallet
                        onPressed: root.retryWallet()
                    }
                }
                Body {
                    visible: root.hasBridge && wallet.status === "choose"
                    text: "More than one wallet is installed. Pick the one Logos Pioneers should ask for proofs."
                }
                Repeater {
                    model: wallet.status === "choose" ? wallet.wallets : []
                    delegate: Action {
                        required property var modelData
                        look: root.look
                        label: "Use " + modelData.display_name
                        onPressed: {
                            root.activeMode = ""
                            root.statusReadWarning = ""
                            root.walletFeedbackPending = true
                            root.statusKind = "preparing"
                            root.statusBadge = "Waiting"
                            root.stage = "Connecting to " + modelData.display_name + "…"
                            wallet.chooseWallet(modelData.module)
                        }
                    }
                }
            }

            // ── Unknown network notice (never falls back to a default) ───────────────
            Card {
                visible: root.bridgeReady && root.configLoaded && !root.resolved.known
                Heading { text: "Network not set up" }
                Body {
                    text: root.walletZoneLabel !== ""
                        ? ("This network (" + root.walletZoneLabel + ") is not set up in Logos Pioneers yet. Both actions are disabled. Switch Names Wallet to a supported test network, then try again.")
                        : "This network is not set up in Logos Pioneers yet. Both actions are disabled. Switch Names Wallet to a supported test network, then try again."
                    color: look.alarm
                }
                RowLayout {
                    spacing: 12
                    Action {
                        look: root.look
                        label: "Try again"
                        busyLabel: "Checking…"
                        busy: root.checkingWallet
                        working: root.checkingWallet
                        enabledNow: !root.checkingWallet && !root.requestActive
                        onPressed: root.retryWallet()
                    }
                }
            }

            // ── Numbered steps (collapsible) ─────────────────────────────────────────
            Card {
                visible: root.showGuide
                Heading { text: "How it works" }
                Repeater {
                    model: Logic.doorSteps(root.step)
                    delegate: RowLayout {
                        id: stepRow
                        required property var modelData
                        readonly property bool now: modelData.state === "now"
                        Layout.fillWidth: true
                        Layout.topMargin: 4
                        spacing: 12
                        Rectangle {
                            Layout.alignment: Qt.AlignTop
                            Layout.preferredWidth: look.px(24); Layout.preferredHeight: look.px(24); radius: width / 2
                            color: stepRow.now ? look.brass : "transparent"
                            border.width: 1
                            border.color: stepRow.modelData.state === "later" ? look.line : look.brass
                            Text {
                                anchors.centerIn: parent
                                textFormat: Text.PlainText
                                text: stepRow.modelData.state === "done" ? "✓" : String(stepRow.modelData.n)
                                color: stepRow.now ? look.slate : look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                font.weight: Font.DemiBold
                            }
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 4
                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: stepRow.modelData.text
                                color: stepRow.modelData.state === "later" ? look.dim : look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(16)
                                font.weight: stepRow.now ? Font.DemiBold : Font.Normal
                                wrapMode: Text.Wrap
                            }
                            Body {
                                visible: stepRow.now
                                text: stepRow.modelData.n === 2 && poll.running
                                    ? "Names Wallet is open with the request. Approve the proof there, then come back here."
                                    : stepRow.modelData.detail
                            }
                        }
                    }
                }
                RowLayout {
                    visible: root.proofReturned
                    Layout.topMargin: 4
                    spacing: 16
                    Action { look: root.look; label: "Got it"; onPressed: root.finishGuide() }
                }
            }

            // ── Primary use: Check in this app (off-chain proof, no account access) ──
            Card {
                Heading { text: "Check in this app" }
                Body {
                    visible: root.configLoaded && root.resolved.known && !root.resolved.nftProgramValid
                    text: "No NFT program is set up for " + root.resolved.networkLabel + " yet. Both actions are disabled until one is configured in networks.mjs."
                    color: look.alarm
                }
                Body {
                    text: root.resolved.collectionValid
                        ? "Ask Names Wallet to prove you hold an NFT of " + root.collectionLabel + ". No account access is requested."
                        : "Enter the collection id below, then ask Names Wallet to prove you hold one of its NFTs. No account access is requested."
                }
                Field {
                    Layout.fillWidth: true
                    look: root.look
                    code: true
                    hint: root.activeNetwork && root.activeNetwork.collection
                        ? "Override collection id (default: " + Logic.shortId(root.activeNetwork.collection) + ")"
                        : "Collection id (base58)"
                    text: root.collectionOverride
                    onTextChanged: if (text !== root.collectionOverride) root.collectionOverride = text
                    onAccepted: if (root.bridgeReady && root.networkReady && root.resolved.readyOffchain && !root.requestActive) root.startRequest(false)
                }
                Body {
                    visible: root.collectionOverride.trim() !== "" && !root.resolved.collectionValid
                    text: "That does not look like a base58 collection id (32 to 44 characters)."
                    color: look.alarm
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        look: root.look
                        strong: true
                        changes: true
                        busy: root.requestActive
                        working: root.activeMode === "offchain" && root.requestActive
                        label: root.proofReturned ? "Check in again" : "Check in this app"
                        busyLabel: Logic.buttonBusyLabel(root.statusKind, root.elapsedSeconds)
                        enabledNow: root.bridgeReady && root.networkReady && root.resolved.readyOffchain && !root.requestActive
                        onPressed: root.startRequest(false)
                    }
                }
            }

            // ── Live request & verification status ───────────────────────────────────
            Card {
                visible: root.stage !== "" || root.statusReadWarning !== ""
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10
                    Rectangle {
                        visible: root.statusBadge !== ""
                        implicitWidth: badgeText.implicitWidth + 18
                        implicitHeight: 26
                        radius: 13
                        color: "transparent"
                        border.width: 1
                        border.color: root.statusKind === "valid" ? look.good
                            : root.statusKind === "refused" ? look.alarm
                            : root.statusKind === "unverified" ? look.line
                            : look.brass
                        Text {
                            id: badgeText
                            anchors.centerIn: parent
                            textFormat: Text.PlainText
                            text: root.statusBadge
                            color: root.statusKind === "valid" ? look.good
                                : root.statusKind === "refused" ? look.alarm
                                : root.statusKind === "unverified" ? look.ink
                                : look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            font.weight: Font.DemiBold
                        }
                    }
                    Heading {
                        text: root.activeMode === "onchain" ? "On-chain proof status"
                            : root.activeMode === "offchain" ? "Proof status"
                            : "Status"
                    }
                }
                Text {
                    visible: root.stage !== ""
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                    text: root.stage
                    color: root.statusKind === "valid" ? look.good
                        : (root.statusKind === "refused" || Logic.isProblem(root.stage)) ? look.alarm
                        : look.ink
                    font.family: look.sans
                    font.pixelSize: look.px(16)
                    font.weight: Font.Medium
                    wrapMode: Text.Wrap
                }
                Body {
                    visible: root.statusReadWarning !== ""
                    text: root.statusReadWarning
                    color: look.alarm
                }
                RowLayout {
                    visible: poll.running
                    Layout.topMargin: 2
                    spacing: 18
                    Link {
                        look: root.look
                        text: "Check status"
                        onPressed: root.pollOnce(true)
                    }
                    Link {
                        visible: root.canCancel && !root.cancelling
                        look: root.look
                        text: "Cancel request"
                        onPressed: root.cancelActive()
                    }
                }
            }

            // ── Pass verification result card (shows real outcome code + trust note) ──
            Card {
                visible: root.proofReturned && root.passInfo !== null && root.passInfo.shapeValid
                Heading {
                    text: root.passInfo && root.passInfo.verified
                        ? "Verified pass"
                        : (root.passInfo && root.passInfo.outcomeCode !== ""
                            ? ("Pass check: " + root.passInfo.outcomeCode)
                            : "Pass returned by Names")
                }
                FactRow {
                    look: root.look
                    key: "Outcome"
                    value: root.passInfo ? root.passInfo.statusLine : ""
                    tone: root.passInfo && root.passInfo.verified
                        ? look.good
                        : (root.passInfo && root.passInfo.outcomeCode !== "" ? look.alarm : look.ink)
                }
                FactRow {
                    visible: root.passInfo !== null && root.passInfo.establishes !== ""
                    look: root.look
                    key: "Establishes"
                    value: root.passInfo ? root.passInfo.establishes : ""
                }
                FactRow { look: root.look; key: "Pass id"; value: root.passInfo ? root.passInfo.passIdShort : ""; monospace: true }
                FactRow {
                    visible: root.passInfo !== null && root.passInfo.windowLine !== ""
                    look: root.look
                    key: "Window"
                    value: root.passInfo ? root.passInfo.windowLine : ""
                }
                FactRow {
                    visible: root.passInfo !== null && root.passInfo.onchainLine !== ""
                    look: root.look
                    key: "On chain"
                    value: root.passInfo ? root.passInfo.onchainLine : ""
                }
                FactRow { look: root.look; key: "Reveals"; value: root.passInfo ? root.passInfo.reveals : "" }
                FactRow { look: root.look; key: "Does not reveal"; value: root.passInfo ? root.passInfo.doesNotReveal : "" }
                Body { text: root.passInfo ? root.passInfo.trustNote : "" }
            }

            // ── Secondary use: On-chain ("Sign the members' book") ───────────────────
            Card {
                Heading { text: "On-chain use" }
                Body {
                    text: "Sign the members' book on chain using a private membership proof. When supported, you pick the public acting account inside Names Wallet."
                }
                Body {
                    text: "Current Names Wallet builds refuse on-chain proof requests until the wallet adds the acting-account picker and pinned gate."
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        look: root.look
                        changes: true
                        busy: root.requestActive
                        working: root.activeMode === "onchain" && root.requestActive
                        label: "Sign the members' book"
                        busyLabel: Logic.buttonBusyLabel(root.statusKind, root.elapsedSeconds)
                        enabledNow: root.bridgeReady && root.networkReady && root.resolved.readyOnchain && !root.requestActive
                        onPressed: root.startRequest(true)
                    }
                }
                Body {
                    visible: !root.resolved.consumerValid || !root.resolved.submissionIdValid
                    text: "Add a consumer program id and submission id in Technical details (or networks.mjs) to try an on-chain request."
                }
            }

            // ── What a pass reveals and what it does not ─────────────────────────────
            Card {
                Heading { text: "What a pass reveals" }
                FactRow {
                    look: root.look
                    key: "Reveals"
                    value: "That you hold an NFT of this collection, a pass id, and when it starts and ends. Two apps shown the same pass id can tell it is the same holder, not who you are. On-chain use also names the public acting account you pick in Names."
                }
                FactRow {
                    look: root.look
                    key: "Does not reveal"
                    value: "Which NFT you hold, which account holds it, your balances, or your other NFTs. This app never asks for account access."
                }
                FactRow {
                    look: root.look
                    key: "Limits"
                    value: "Proving takes about 10 minutes on a 16 GB computer and holds about 5 million fee reserve (mostly returned). Testnet only."
                }
            }

            // ── Technical details (per-network config & full ids) ────────────────────
            TechDetails {
                look: root.look
                title: "Technical details"
                summary: !root.resolved.known
                    ? "Network not set up"
                    : root.resolved.collectionValid
                        ? root.resolved.networkId + " · Collection " + Logic.shortId(root.resolved.collection)
                        : root.resolved.networkId + " · No collection set"
                FactRow { look: root.look; key: "Network"; value: root.resolved.known ? (root.resolved.networkLabel + " (testnet only)") : "Not set up in networks.mjs" }
                FactRow { look: root.look; key: "RPC"; value: root.resolved.rpc !== "" ? root.resolved.rpc : "Not set"; monospace: root.resolved.rpc !== "" }
                FactRow { look: root.look; key: "Zone id"; value: root.resolved.zoneId !== "" ? root.resolved.zoneId : "Not set"; monospace: root.resolved.zoneId !== "" }
                FactRow { look: root.look; key: "NFT program"; value: root.resolved.nftProgram !== "" ? root.resolved.nftProgram : "Not set in networks.mjs"; monospace: root.resolved.nftProgram !== "" }
                FactRow { look: root.look; key: "Gate"; value: root.resolved.gate !== "" ? root.resolved.gate : "Not set in networks.mjs"; monospace: root.resolved.gate !== "" }
                FactRow { look: root.look; key: "Gate image"; value: root.resolved.gateImageId !== "" ? root.resolved.gateImageId : "Not set in networks.mjs"; monospace: root.resolved.gateImageId !== "" }
                FactRow { look: root.look; key: "Collection"; value: root.resolved.collection !== "" ? root.resolved.collection : "Not set"; monospace: root.resolved.collection !== "" }
                FactRow {
                    look: root.look
                    key: "Art source"
                    value: root.artSourceLabel !== "" ? root.artSourceLabel : (root.artState === "loading" ? "Loading from LEZ…" : "Not loaded")
                }
                FactRow {
                    look: root.look
                    key: "Art CID"
                    value: root.artCidLoaded !== "" ? root.artCidLoaded : (root.artTargetConfig.artCid !== "" ? root.artTargetConfig.artCid : "Not set")
                    monospace: root.artCidLoaded !== "" || root.artTargetConfig.artCid !== ""
                }
                FactRow {
                    visible: root.artCollectionUri !== ""
                    look: root.look
                    key: "Collection URI"
                    value: root.artCollectionUri
                    monospace: true
                }
                FactRow {
                    visible: root.artProgram !== ""
                    look: root.look
                    key: "Art program"
                    value: root.artProgram
                    monospace: true
                }
                FactRow {
                    visible: root.artMetaLine !== ""
                    look: root.look
                    key: "Art file"
                    value: root.artMetaLine
                    monospace: true
                }
                FactRow { look: root.look; key: "Consumer"; value: root.resolved.consumer !== "" ? root.resolved.consumer : "Not set"; monospace: root.resolved.consumer !== "" }
                FactRow { look: root.look; key: "Submission id"; value: root.resolved.submissionId !== "" ? root.resolved.submissionId : "Not set"; monospace: root.resolved.submissionId !== "" }
                FactRow {
                    visible: root.lastVerdict !== null && !!root.lastVerdict.name
                    look: root.look
                    key: "Outcome code"
                    value: root.lastVerdict && root.lastVerdict.name ? String(root.lastVerdict.name) : ""
                    monospace: true
                }
                FactRow {
                    visible: root.lastVerdict !== null && root.lastVerdict.blockId !== null && root.lastVerdict.blockId !== undefined
                    look: root.look
                    key: "Block"
                    value: root.lastVerdict && root.lastVerdict.blockId !== null && root.lastVerdict.blockId !== undefined ? String(root.lastVerdict.blockId) : ""
                    monospace: true
                }
                FactRow {
                    visible: root.passInfo !== null && root.passInfo.passIdFull !== ""
                    look: root.look
                    key: "Pass id"
                    value: root.passInfo ? root.passInfo.passIdFull : ""
                    monospace: true
                }
                FactRow {
                    visible: root.lastProof !== null && !!root.lastProof.gate
                    look: root.look
                    key: "Returned gate"
                    value: root.lastProof && root.lastProof.gate ? String(root.lastProof.gate) : ""
                    monospace: true
                }
                FactRow {
                    visible: root.lastProof !== null && !!root.lastProof.tx_hash
                    look: root.look
                    key: "Prove tx"
                    value: root.lastProof && root.lastProof.tx_hash ? String(root.lastProof.tx_hash) : ""
                    monospace: true
                }
                FactRow {
                    visible: root.lastProof !== null && !!root.lastProof.act_tx_hash
                    look: root.look
                    key: "Act tx"
                    value: root.lastProof && root.lastProof.act_tx_hash ? String(root.lastProof.act_tx_hash) : ""
                    monospace: true
                }
                Body { text: "Consumer program id for on-chain use (defaults live in networks.mjs):" }
                Field {
                    Layout.fillWidth: true
                    look: root.look
                    code: true
                    hint: "Consumer program id for on-chain use (base58)"
                    text: root.consumerOverride
                    onTextChanged: if (text !== root.consumerOverride) root.consumerOverride = text
                }
                Body {
                    visible: root.consumerOverride.trim() !== "" && !root.resolved.consumerValid
                    text: "That does not look like a base58 consumer program id (32 to 44 characters)."
                    color: look.alarm
                }
                Body { text: "Submission id for on-chain use (64 hex; defaults live in networks.mjs):" }
                Field {
                    Layout.fillWidth: true
                    look: root.look
                    code: true
                    hint: "Submission id for on-chain use (64 hex)"
                    text: root.submissionIdOverride
                    onTextChanged: if (text !== root.submissionIdOverride) root.submissionIdOverride = text
                }
                Body {
                    visible: root.submissionIdOverride.trim() !== "" && !root.resolved.submissionIdValid
                    text: "That does not look like a 64-character hex submission id."
                    color: look.alarm
                }
                FactRow { look: root.look; key: "Proof"; value: "Runs in Names Wallet. This app asks for membership-proof only, never account access, and verifies off-chain proofs against the network RPC itself." }
            }
        }
    }

    // ── Parts of this screen (shared kit is in ./kit) ───────────────────────────────

    component Card: Rectangle {
        default property alias content: cardColumn.data
        Layout.fillWidth: true
        implicitHeight: cardColumn.implicitHeight + 36
        radius: 8
        color: root.look.card
        border.width: 1
        border.color: root.look.line
        ColumnLayout {
            id: cardColumn
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 18 }
            spacing: 10
        }
    }

    component Heading: Text {
        textFormat: Text.PlainText
        Layout.fillWidth: true
        color: root.look.ink
        font.family: root.look.sans
        font.pixelSize: root.look.px(19)
        font.weight: Font.DemiBold
        wrapMode: Text.Wrap
    }

    component Body: Text {
        textFormat: Text.PlainText
        Layout.fillWidth: true
        color: root.look.dim
        font.family: root.look.sans
        font.pixelSize: root.look.px(15)
        lineHeight: 1.2
        wrapMode: Text.Wrap
    }
}
