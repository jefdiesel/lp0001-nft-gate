// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (LP-0001): Basecamp QML view.
// Talks to its wallet ONLY through the Names Wallet SDK 1.1 (`NamesWalletSDK.mjs`, unchanged):
// checks for Names Wallet (`names`) first and falls back to the built-in wallet
// (`logos_pioneers_core`) using the same SDK path. All chain reads and faucet requests go
// through `logos_pioneers_core` (Basecamp's QML sandbox denies direct network access).
// Supports plain `qml` preview via `stubMode` ("empty", "funded", "claimed", "entered",
// "entered_pioneer_name", "names_wallet", "not_deployed", "prover_missing", "room_full",
// "first_line_done", "claim_running_shield", "claim_running_prove", "claim_done",
// "room_closed_share", "syncing").

import QtQuick
import QtQuick.Layouts
import Logos.Theme
import "NamesWalletSDK.mjs" as SDK
import "networks.mjs" as Networks
import "verify.mjs" as Verify
import "pioneers_ui.mjs" as Ui
import "StubModule.mjs" as Stub
import "kit"

Item {
    id: root
    objectName: "logosPioneers.root"
    property Look look: Look {}

    // Set `stubMode` (e.g. "empty", "funded", "claimed", "entered", "entered_pioneer_name",
    // "names_wallet", "not_deployed", "prover_missing", "room_full", "first_line_done",
    // "claim_running_shield", "claim_running_prove", "claim_done", "room_closed_share", "syncing") to render screen states in plain `qml`.
    property string stubMode: ""
    property var activeBridge: null
    property var sdkInst: null

    // ── Wallet & module state ────────────────────────────────────────────────
    property string activeWalletModule: Ui.CORE_MODULE
    property bool usingNamesWallet: false
    property bool namesWalletAvailable: false
    property string walletStatus: "checking"
    property string walletProblem: ""
    property bool walletConnected: false
    property string activePublicAccount: ""
    property string activePrivateAccount: ""
    property string publicBalance: "0"
    property string privateBalance: "0"
    property string pendingPrivateBalance: "0"
    property string runCostNeeded: Ui.COST_ESTIMATE.fullRunNeeded

    // Built-in core status
    property var coreStatus: null
    property bool deployed: false
    // `deployed` came from the core (until then it is the app's built-in config; the
    // "not deployed" notice needs the core's word).
    property bool deployedKnown: false
    // Built-in wallet: the core answered status, its sync (Ui.coreSyncView), and what it showed.
    property bool coreAnswered: false
    property var coreSync: ({ known: false, fresh: false, running: false, seconds: 0, busy: false, error: "" })
    property bool coreHelperInstalled: false
    property string coreWalletError: ""
    property var coreView: null
    // After a transaction: {kind, before, startedMs} until its result shows (see watchTx).
    property var txWatch: null
    // "Refresh balance" was pressed: the button says "Checking…" until a sync that started after the press is in.
    property double balanceCheckAskedMs: 0
    property string txWatchLine: ""
    property bool proverReady: false
    property bool proverInstallConfigured: false
    property string proverMessage: ""
    property string walletDir: ""
    property string builtinPublicAccount: ""
    property string builtinPublicInitialKey: ""
    property string builtinPrivateAccount: ""
    property bool holdsNft: false
    property bool roomEntered: false
    property int myEntryNumber: 0
    property string myEntryMessage: ""
    property string myEntryDate: ""
    property int myEntryBlockId: 0

    // Network & program IDs (from core status, falling back to networks.mjs)
    property string networkLabel: "Logos LEZ testnet 0.4.1"
    property string nftProgram: ""
    property string gateProgram: ""
    property string mintProgram: ""
    property string roomProgram: ""
    property string roomState: ""
    property string collectionId: ""
    property string submissionId: ""
    property string artCid: ""
    property string faucetUrl: ""
    property string faucetDefaultUrl: ""
    property bool faucetCustom: false

    // ── Collection art state (verified RGBA pixels from logos_pioneers_core.art_pixels) ──
    property string artState: "loading"
    property var artPixels: null
    property string artError: ""
    property string artManifestHash: ""
    property string artSourceLabel: ""
    property string artCidLoaded: ""

    // ── Faucet UI state ──────────────────────────────────────────────────────
    property string faucetFieldAddress: ""
    property string faucetState: ""         // "" | asking | waiting | arrived | error
    property string faucetLine: ""
    property bool faucetRequestedOnce: false
    property bool coreFaucetClaimed: false
    property string faucetClaimedAmount: Ui.COST_ESTIMATE.faucetAmount
    property var faucetClaimedMap: ({})
    // Accounts whose "Share on X" post was copied (optional step 4 done). The core keeps the list
    // in its settings, so it survives a restart; `status` returns it as `post_copied`.
    property var postCopiedFor: ({})
    readonly property bool postCopiedNow: activePublicAccount !== "" && postCopiedFor[activePublicAccount] === true
    property string faucetSettingDraft: ""
    property string faucetSettingLine: ""
    property bool showRecoveryNote: false
    property string copyFeedback: ""
    property string copyFeedbackFor: ""

    // ── In-app approval sheets (for built-in wallet SDK requests) ────────────
    property var pendingAccessRequest: null
    property var pendingClaimRequest: null
    // Each Claim press gets a number; replies from an older attempt are ignored (an expired earlier
    // request once reset a running claim to "problem", 2026-12-17).
    property int claimAttempt: 0
    property var pendingProofRequest: null
    property string pendingProofMessage: ""
    property var pendingEnterCallRequest: null

    // ── Claim & Enter live status ────────────────────────────────────────────
    property bool claimBusy: false
    property var activeClaimReq: null
    property string claimLine: ""
    property bool claimIsProblem: false
    property bool claimOfferBuiltin: false
    property bool claimStartedNeedsShield: true
    property real claimPartStartedMs: 0
    property string claimLastPartId: ""
    property int claimElapsedSeconds: 0

    property string roomMessage: ""
    property bool enterBusy: false
    property var activeProofReq: null
    property var activeEnterReq: null
    property string enterLine: ""
    property bool enterIsProblem: false
    property bool enterOfferBuiltin: false
    property real enterPartStartedMs: 0
    property string enterLastPartId: ""
    property int enterElapsedSeconds: 0
    property string inspectStepId: ""
    property bool installingProver: false
    property string installJobId: ""
    property string installLine: ""

    // ── Room entries list (newest-last by number) & LNS reverse cache ────────
    property bool roomLoading: false
    property bool roomLoaded: false
    property var roomEntries: []
    property int roomTotal: 0
    property bool roomCountKnown: false
    property int roomCap: 1111
    property int roomFirstLine: 111
    property bool roomFull: false
    property string roomError: ""
    property var lnsNames: ({})
    property var lnsInFlight: ({})

    readonly property var messageCheck: Ui.validateRoomMessage(roomMessage)
    readonly property bool anyBusy: claimBusy || enterBusy || installingProver
    // Entering is off while the room is closed; the next update turns this on. Claiming works as before.
    readonly property bool roomOpen: true
    readonly property bool stubShowsRoomStep: stubMode === "claimed" || stubMode === "claim_done" || stubMode === "room_full"
    readonly property bool effectiveRoomOpen: roomOpen || stubShowsRoomStep
    readonly property string roomSoonLine: "The room opens soon. Claim your Pioneer now; you can enter after the next update."
    readonly property bool canAffordClaimNow: Ui.canAffordClaim(publicBalance, privateBalance, pendingPrivateBalance)
    readonly property bool canAffordEnterNow: Ui.canAffordEnter(publicBalance, privateBalance, pendingPrivateBalance)
    readonly property bool claimNeedsShieldNow: Ui.claimNeedsShield(privateBalance, pendingPrivateBalance)
    readonly property bool balancesKnown: usingNamesWallet || coreSync.known
    readonly property string balanceLine: claimBusy
        ? "Claiming your Pioneer…"
        : !balancesKnown ? ""
        : ((!effectiveRoomOpen && holdsNft && !roomEntered)
        ? "You hold a Logos Pioneer. The room opens soon."
        : Ui.balanceSummaryLine(publicBalance, privateBalance, runCostNeeded, {
        holdsNft: holdsNft,
        entered: roomEntered,
        roomFull: roomFull,
        pendingPrivateBal: pendingPrivateBalance
    }))
    readonly property string claimPrereq: Ui.claimPrereqLine({
        deployed: deployed,
        holdsNft: holdsNft,
        publicBal: publicBalance,
        privateBal: privateBalance,
        pendingPrivateBal: pendingPrivateBalance,
        usingNamesWallet: usingNamesWallet,
        proverReady: proverReady
    })
    readonly property string enterPrereq: Ui.enterPrereqLine({
        deployed: deployed,
        holdsNft: holdsNft,
        entered: roomEntered,
        roomFull: roomFull,
        roomCap: roomCap,
        publicBal: publicBalance,
        privateBal: privateBalance,
        pendingPrivateBal: pendingPrivateBalance,
        usingNamesWallet: usingNamesWallet,
        proverReady: proverReady
    })
    readonly property bool faucetClaimedNow: Ui.isFaucetClaimedForAccount({
        target: faucetFieldAddress,
        usingNamesWallet: usingNamesWallet,
        builtinPublicAccount: builtinPublicAccount,
        builtinPublicInitialKey: builtinPublicInitialKey,
        coreFaucetClaimed: coreFaucetClaimed,
        claimedMap: faucetClaimedMap
    })
    readonly property var ownRoomEntry: Ui.findOwnRoomEntry(roomEntries, activePublicAccount, usingNamesWallet ? 0 : myEntryNumber)
    readonly property var postedEntryView: Ui.formatPostedEntry(ownRoomEntry, myEntryNumber, myEntryMessage, myEntryDate, myEntryBlockId, lnsNames, activePublicAccount)
    readonly property var itemView: Ui.pioneerItemView({
        holds: holdsNft,
        entered: roomEntered,
        number: postedEntryView.number,
        blockId: postedEntryView.blockId,
        date: postedEntryView.date,
        message: postedEntryView.message,
        firstLine: roomFirstLine,
        publicBalance: publicBalance,
        privateBalance: privateBalance,
        balancesKnown: balancesKnown,
        roomFull: roomFull,
        nextStep: stepsModel.steps.filter(function(st) { return st.id === stepsModel.current })[0] || null
    })
    readonly property string shareText: Ui.shareText({
        holdsNft: holdsNft,
        entered: roomEntered,
        number: postedEntryView.number,
        username: Ui.pioneerName(postedEntryView.number),
        lnsName: lnsNames[Ui.stripAccountPrefix(activePublicAccount)] || ""
    })
    readonly property var stepsModel: Ui.pioneerSteps({
        faucetClaimed: faucetClaimedNow,
        faucetClaimedAmount: faucetClaimedAmount,
        publicBalance: publicBalance,
        privateBalance: privateBalance,
        pendingPrivateBalance: pendingPrivateBalance,
        holdsNft: holdsNft,
        roomOpen: effectiveRoomOpen,
        roomEntered: roomEntered,
        roomFull: roomFull,
        entryNumber: postedEntryView.number,
        entryActor: postedEntryView.displayActor,
        entryMessage: postedEntryView.message,
        claimBusy: claimBusy,
        enterBusy: enterBusy,
        postCopied: postCopiedNow
    })
    readonly property string currentStepId: stepsModel.current
    onCurrentStepIdChanged: {
        if (inspectStepId === currentStepId) inspectStepId = ""
    }
    readonly property var stepFaucet: stepsModel.steps[0]
    readonly property var stepClaim: stepsModel.steps[1]
    readonly property var stepEnter: stepsModel.steps[2]
    readonly property var stepShare: stepsModel.steps[3]
    readonly property var claimSummary: Ui.claimApprovalSummary()
    readonly property var enterSummary: Ui.proofApprovalSummary(activePublicAccount, roomMessage)
    readonly property string pioneerBeforeLine: Ui.pioneerBeforeEnterText(effectiveRoomOpen, roomCountKnown, roomTotal)
    readonly property var claimPartsList: Ui.claimParts(activeClaimReq ? {
        state: activeClaimReq.state,
        phase: activeClaimReq.phase,
        step: activeClaimReq.step,
        error: activeClaimReq.error,
        failedPhase: activeClaimReq.failedPhase,
        needShield: claimStartedNeedsShield,
        elapsedSeconds: (typeof activeClaimReq.elapsedSeconds === "number")
            ? activeClaimReq.elapsedSeconds
            : (typeof activeClaimReq.elapsed_seconds === "number" ? activeClaimReq.elapsed_seconds : claimElapsedSeconds)
    } : (claimBusy ? {
        state: "running",
        phase: claimStartedNeedsShield ? "shield" : "prove",
        needShield: claimStartedNeedsShield,
        elapsedSeconds: claimElapsedSeconds
    } : {
        state: "",
        needShield: claimNeedsShieldNow
    }))
    readonly property var enterPartsList: Ui.enterParts((activeProofReq || activeEnterReq) ? {
        proofReq: activeProofReq,
        callReq: activeEnterReq,
        elapsedSeconds: enterElapsedSeconds
    } : (enterBusy ? {
        state: "running",
        phase: "prove",
        elapsedSeconds: enterElapsedSeconds
    } : null))

    // Hidden TextEdit used only to copy plain text to the system clipboard cleanly.
    TextEdit {
        id: clipHelper
        visible: false
        readOnly: false
    }

    // Copying the post (step 4's "Copy post" or the item card's "Copy post for X") completes the
    // optional step 4 (nothing can check X), for this account, for good.
    function copyPost(which) {
        copyToClipboard(shareText, which)
        var acct = activePublicAccount
        if (acct === "" || postCopiedNow) return
        var copied = {}
        var had = Object.keys(postCopiedFor || {})
        for (var i = 0; i < had.length; i++) copied[had[i]] = true
        copied[acct] = true
        postCopiedFor = copied
        callModule(Ui.CORE_MODULE, "mark_post_copied", [String(acct)], function(raw) {}, 15000)
    }

    function copyToClipboard(text, which) {
        clipHelper.text = String(text || "")
        clipHelper.selectAll()
        clipHelper.copy()
        copyFeedbackFor = which || "account"
        copyFeedback = "Copied."
        copyResetTimer.restart()
    }

    Timer {
        id: copyResetTimer
        interval: 2000
        repeat: false
        onTriggered: { root.copyFeedback = ""; root.copyFeedbackFor = "" }
    }

    // While the built-in wallet syncs, or until a transaction's result shows, ask again.
    Timer {
        id: walletPollTimer
        interval: root.usingNamesWallet ? 15000 : 3000
        repeat: true
        running: root.txWatch !== null || (!root.usingNamesWallet && (root.coreSync.running || root.balanceCheckAskedMs > 0))
        onTriggered: root.pollWallet()
    }

    Timer {
        id: proofPollTimer
        interval: 2000
        repeat: true
        running: root.activeProofReq !== null && root.enterBusy && root.pendingProofRequest === null
        onTriggered: root.pollMembershipProof()
    }

    Timer {
        id: installPollTimer
        interval: 2000
        repeat: true
        running: root.installingProver && root.installJobId !== ""
        onTriggered: root.pollInstallJob()
    }

    Timer {
        id: progressTickTimer
        interval: 1000
        repeat: true
        running: root.stubMode === "" && (root.claimBusy || root.enterBusy)
        onTriggered: {
            var now = Date.now()
            if (root.claimBusy && root.claimPartStartedMs > 0) {
                root.claimElapsedSeconds = Math.max(0, Math.floor((now - root.claimPartStartedMs) / 1000))
            }
            if (root.enterBusy && root.enterPartStartedMs > 0) {
                root.enterElapsedSeconds = Math.max(0, Math.floor((now - root.enterPartStartedMs) / 1000))
            }
        }
    }

    function stepGlyph(st) {
        if (st === "done") return "✓"
        if (st === "now") return "●"
        return "○"
    }

    function partGlyph(st) {
        if (st === "done") return "✓"
        if (st === "running") return "●"
        if (st === "failed") return "✕"
        return "○"
    }

    function partLetter(idx) {
        if (idx === 0) return "a."
        if (idx === 1) return "b."
        return "c."
    }

    // "Show my room entry" on the item card: open step 3's entry (ACCESS GRANTED, block, note) and scroll to it.
    function showOwnEntry() {
        inspectStepId = "enter"
        Qt.callLater(function() {
            var y = step3Card.mapToItem(mainCol, 0, 0).y + mainCol.y - look.edge
            flick.contentY = Math.max(0, Math.min(y, flick.contentHeight - flick.height))
        })
    }

    function toggleInspectStep(stepId) {
        if (inspectStepId === stepId) inspectStepId = ""
        else inspectStepId = stepId
    }

    function syncClaimPartTimer(req) {
        if (stubMode !== "") return
        var parts = Ui.claimParts(req ? {
            state: req.state,
            phase: req.phase,
            step: req.step,
            needShield: claimStartedNeedsShield
        } : null)
        var runningId = ""
        for (var i = 0; i < parts.length; i++) {
            if (parts[i].state === "running") {
                runningId = parts[i].id
                break
            }
        }
        if (runningId !== "" && runningId !== claimLastPartId) {
            claimLastPartId = runningId
            claimPartStartedMs = Date.now()
            claimElapsedSeconds = 0
        }
    }

    function syncEnterPartTimer(proofReq, callReq) {
        if (stubMode !== "") return
        var parts = Ui.enterParts({ proofReq: proofReq, callReq: callReq })
        var runningId = ""
        for (var i = 0; i < parts.length; i++) {
            if (parts[i].state === "running") {
                runningId = parts[i].id
                break
            }
        }
        if (runningId !== "" && runningId !== enterLastPartId) {
            enterLastPartId = runningId
            enterPartStartedMs = Date.now()
            enterElapsedSeconds = 0
        }
    }

    Component {
        id: oneShotTimer
        Timer {
            property var thenFn: null
            onTriggered: {
                var fn = thenFn
                thenFn = null
                destroy()
                if (fn) fn()
            }
        }
    }

    // ── Bridge & SDK bootstrap ───────────────────────────────────────────────

    function resolveBridge() {
        if (activeBridge) return activeBridge
        if (stubMode !== "" || typeof logos === "undefined" || !logos) {
            activeBridge = Stub.createStubBridge(stubMode !== "" ? stubMode : "empty")
            return activeBridge
        }
        activeBridge = logos
        return activeBridge
    }

    function callModule(moduleName, method, args, callback, timeoutMs) {
        var b = resolveBridge()
        if (!b) return false
        var strArgs = SDK.textArgs(args || [])
        if (b.callModuleAsync) {
            b.callModuleAsync(moduleName, method, strArgs, callback, timeoutMs || 30000)
            return true
        }
        if (b.callModule) {
            Qt.callLater(function() {
                var raw = ""
                try { raw = b.callModule(moduleName, method, strArgs) } catch (e) { raw = "" }
                if (callback) callback(raw)
            })
            return true
        }
        return false
    }

    function ensureSdk() {
        if (sdkInst) return sdkInst
        sdkInst = SDK.create({
            wallets: Ui.CANDIDATE_WALLETS,
            call: function(moduleName, method, args, cb, ms) {
                return root.callModule(moduleName, method, args, cb, ms)
            },
            later: function(fn, ms) {
                var t = oneShotTimer.createObject(root, { interval: Math.max(1, ms) })
                t.thenFn = fn
                t.start()
            },
            open: function(appName) {
                var b = resolveBridge()
                if (b && b.request && appName && appName !== Ui.APP_NAME) {
                    b.request("basecamp.apps.launch", { app: appName }, function() {})
                }
            },
            changed: function(w) {
                root.walletStatus = w.state
                root.walletProblem = w.problem
                root.walletConnected = w.state === "connected"
                if (w.current && w.current.module) {
                    root.activeWalletModule = w.current.module
                    root.usingNamesWallet = w.current.module === Ui.NAMES_MODULE
                }
                root.applyGrantedAccounts(w.accounts || [])
            }
        })
        return sdkInst
    }

    function parseJson(raw) {
        var cur = raw
        for (var i = 0; i < 2 && typeof cur === "string"; i++) {
            try { cur = JSON.parse(cur) } catch (e) { break }
        }
        return cur
    }

    function setFaucetFieldAddress(addr) {
        var next = String(addr || "")
        faucetFieldAddress = next
        if (typeof faucetAddressField !== "undefined" && faucetAddressField && faucetAddressField.text !== next) {
            faucetAddressField.text = next
        }
    }

    function markFaucetClaimed(target, amount) {
        var key = String(target || "").trim()
        var nextMap = {}
        var keys = Object.keys(faucetClaimedMap || {})
        for (var i = 0; i < keys.length; i++) {
            nextMap[keys[i]] = faucetClaimedMap[keys[i]]
        }
        if (key !== "") nextMap[key] = true
        if (!usingNamesWallet) {
            coreFaucetClaimed = true
            if (builtinPublicInitialKey !== "") nextMap[builtinPublicInitialKey] = true
            if (builtinPublicAccount !== "") nextMap[builtinPublicAccount] = true
        }
        faucetClaimedMap = nextMap
        if (amount && Ui.normalizeDigits(amount) !== "0") {
            faucetClaimedAmount = Ui.normalizeDigits(amount)
        }
    }

    function syncOwnRoomEntry() {
        var found = Ui.findOwnRoomEntry(roomEntries, activePublicAccount, usingNamesWallet ? 0 : myEntryNumber)
        if (found) {
            roomEntered = true
            myEntryNumber = Number(found.number || 0)
            myEntryMessage = String(found.message || "")
            myEntryDate = String(found.date || "")
            myEntryBlockId = Number(found.blockId || 0)
        } else if (usingNamesWallet) {
            roomEntered = false
            myEntryNumber = 0
            myEntryMessage = ""
            myEntryDate = ""
            myEntryBlockId = 0
        }
    }

    function refreshOwnLnsName() {
        var bare = Ui.stripAccountPrefix(activePublicAccount)
        if (bare === "") return
        lookupLnsReverse(bare, function(name) {
            var clean = typeof name === "string" ? name.trim() : ""
            recordLnsName(bare, clean)
        })
    }

    function applyGrantedAccounts(list) {
        var pub = ""
        var priv = ""
        for (var i = 0; i < list.length; i++) {
            var a = list[i]
            if (!a || !a.account) continue
            if (a.account_kind === "public" || String(a.account).indexOf("Public/") === 0) {
                if (!pub) pub = Ui.stripAccountPrefix(a.account)
            } else if (a.account_kind === "private" || String(a.account).indexOf("Private/") === 0) {
                if (!priv) priv = Ui.stripAccountPrefix(a.account)
            }
        }
        if (pub !== "") {
            activePublicAccount = pub
            setFaucetFieldAddress(Ui.defaultFaucetAccount(usingNamesWallet, pub, builtinPublicInitialKey, builtinPublicAccount))
            syncOwnRoomEntry()
            refreshOwnLnsName()
        }
        if (priv !== "") {
            activePrivateAccount = priv
        }
    }

    function currentConfigObject() {
        return {
            nftProgram: nftProgram,
            gate: gateProgram,
            mintProgram: mintProgram,
            roomProgram: roomProgram,
            roomState: roomState,
            pioneersCollection: collectionId,
            submissionId: submissionId,
            artCid: artCid
        }
    }

    function startUp() {
        var defNet = Networks.resolveConfig(Networks.NETWORKS[Networks.DEFAULT_NETWORK], {})
        networkLabel = defNet.networkLabel
        nftProgram = defNet.nftProgram
        gateProgram = defNet.gate
        mintProgram = defNet.mintProgram
        roomProgram = defNet.roomProgram
        roomState = defNet.roomState
        collectionId = defNet.pioneersCollection
        submissionId = defNet.submissionId
        artCid = defNet.artCid
        faucetUrl = defNet.faucetUrl
        faucetDefaultUrl = defNet.faucetUrl
        faucetSettingDraft = defNet.faucetUrl
        // The app's built-in program IDs until the core answers (deployedKnown).
        deployed = defNet.pioneersDeployed === true

        // 1. Always ensure the built-in wallet is created on first open and load core status.
        refreshCoreStatus(function() {
            loadCollectionArt()
            refreshRoomList()
            if (stubMode === "claim_running_shield") {
                claimBusy = true
                claimStartedNeedsShield = true
                claimElapsedSeconds = 95
                activeClaimReq = { state: "running", phase: "shield", elapsedSeconds: 95 }
                claimLine = Ui.claimStatusLine(activeClaimReq, false)
            } else if (stubMode === "claim_running_prove") {
                claimBusy = true
                claimStartedNeedsShield = true
                claimElapsedSeconds = 252
                activeClaimReq = { state: "running", phase: "prove", elapsedSeconds: 252 }
                claimLine = Ui.claimStatusLine(activeClaimReq, false)
            } else if (stubMode === "claim_done") {
                activeClaimReq = { state: "done", phase: "done" }
                claimLine = Ui.CLAIM_DONE_LINE
            }
            // 2. Probe candidate wallets through Names Wallet SDK (`names` first, else built-in).
            var s = ensureSdk()
            s.listWallets(function(probed) {
                var hasNames = false
                for (var i = 0; i < probed.length; i++) {
                    if (probed[i] && probed[i].module === Ui.NAMES_MODULE && SDK.speaks(probed[i].sdk_version)) {
                        hasNames = true
                    }
                }
                namesWalletAvailable = hasNames
                var pick = Ui.pickStartupWallet(probed)
                selectWalletModule(pick.module)
            })
        })
    }

    function selectWalletModule(moduleName) {
        var s = ensureSdk()
        s.forgetWallet()
        s.wallets = Ui.CANDIDATE_WALLETS.map(function(w) {
            return { module: w.name, display_name: w.display_name, app: w.name === Ui.NAMES_MODULE ? "names_ui" : Ui.APP_NAME }
        })
        s.chooseWallet(moduleName)
        activeWalletModule = moduleName
        usingNamesWallet = moduleName === Ui.NAMES_MODULE
        claimOfferBuiltin = false
        enterOfferBuiltin = false
        pendingAccessRequest = null
        pendingClaimRequest = null
        pendingProofRequest = null
        pendingEnterCallRequest = null
        s.check({}, function(w) {
            if (w.state === "connected") {
                refreshActiveWalletBalances()
                if (!usingNamesWallet) refreshCoreStatus(null)
            } else if (!usingNamesWallet && builtinPublicAccount !== "") {
                activePublicAccount = builtinPublicAccount
                activePrivateAccount = builtinPrivateAccount
                setFaucetFieldAddress(Ui.defaultFaucetAccount(false, builtinPublicAccount, builtinPublicInitialKey, builtinPublicAccount))
                refreshCoreStatus(null)
            }
            syncOwnRoomEntry()
            refreshOwnLnsName()
            resolveRoomEntryNames(roomEntries)
        })
    }

    function refreshCoreStatus(onDone) {
        callModule(Ui.CORE_MODULE, "status", [], function(raw) {
            var st = parseJson(raw)
            if (st && st.ok === true) {
                coreStatus = st
                // Core 0.3.2 answers at once: balances, holding and room are as of its last sync.
                var view = Ui.coreSyncView(st)
                coreAnswered = true
                coreSync = view
                if (balanceCheckAskedMs > 0 && !usingNamesWallet
                        && ((Number(st.synced_at_ms) || 0) >= balanceCheckAskedMs
                            || (view.error !== "" && !view.running)
                            || Date.now() - balanceCheckAskedMs > Ui.TX_WATCH_LIMIT_MS))
                    balanceCheckAskedMs = 0
                coreWalletError = st.wallet_error ? String(st.wallet_error) : ""
                coreHelperInstalled = !!(st.prover && st.prover.helper_installed === true)
                walletDir = String(st.wallet_dir || "")
                if (st.network) {
                    networkLabel = String(st.network.label || networkLabel)
                    deployed = st.network.deployed === true
                    deployedKnown = true
                }
                if (st.programs) {
                    if (st.programs.nft_program) nftProgram = String(st.programs.nft_program)
                    if (st.programs.gate) gateProgram = String(st.programs.gate)
                    mintProgram = String(st.programs.mint_program || "")
                    roomProgram = String(st.programs.room_program || "")
                    roomState = String(st.programs.room_state || "")
                    collectionId = String(st.programs.collection || "")
                    if (st.programs.submission_id) submissionId = String(st.programs.submission_id)
                    if (st.programs.art_cid) artCid = String(st.programs.art_cid)
                }
                if (st.accounts) {
                    builtinPublicAccount = String(st.accounts["public"] || "")
                    builtinPublicInitialKey = String(st.accounts.public_initial_key || "")
                    builtinPrivateAccount = String(st.accounts["private"] || "")
                    if (!usingNamesWallet && builtinPublicAccount !== "") {
                        activePublicAccount = builtinPublicAccount
                        activePrivateAccount = builtinPrivateAccount
                        setFaucetFieldAddress(Ui.defaultFaucetAccount(false, builtinPublicAccount, builtinPublicInitialKey, builtinPublicAccount))
                    }
                }
                if (st.balances && !usingNamesWallet && view.known) {
                    publicBalance = Ui.normalizeDigits(st.balances["public"])
                    privateBalance = Ui.normalizeDigits(st.balances["private"])
                    pendingPrivateBalance = Ui.normalizeDigits(st.balances.pending_private_native)
                }
                if (st.balances && st.balances.full_run_needed) runCostNeeded = Ui.normalizeDigits(st.balances.full_run_needed)
                if (st.holding && !usingNamesWallet) {
                    holdsNft = Ui.mergeStatusFlag(holdsNft, st.holding.holds_nft === true, view)
                }
                if (st.room && typeof st.room === "object" && view.known) {
                    // The room list (refreshRoomList) is newer than a stored status once read.
                    if (!roomLoaded) {
                        roomTotal = Number(st.room.total !== undefined ? st.room.total : roomTotal)
                        if (st.room.initialized === true) roomCountKnown = true
                        if (st.room.cap) roomCap = Number(st.room.cap)
                        if (st.room.first_line) roomFirstLine = Number(st.room.first_line)
                        roomFull = st.room.full === true || (roomCap > 0 && roomTotal >= roomCap)
                    }
                    if (!usingNamesWallet) {
                        roomEntered = Ui.mergeStatusFlag(roomEntered, st.room.entered === true, view)
                        if (st.room.entry_number) myEntryNumber = Number(st.room.entry_number)
                        else if (!roomEntered) myEntryNumber = 0
                        if (st.room.entry_message !== undefined && st.room.entered === true) myEntryMessage = String(st.room.entry_message || "")
                        if (st.room.entry_block_time_ms) myEntryDate = Ui.formatUtcDate(st.room.entry_block_time_ms)
                        if (st.room.entry_block_id) myEntryBlockId = Number(st.room.entry_block_id)
                    }
                }
                coreView = Ui.walletSnapshot({
                    publicBalance: st.balances ? st.balances["public"] : "0",
                    privateBalance: st.balances ? st.balances["private"] : "0",
                    pendingPrivate: st.balances ? st.balances.pending_private_native : "0",
                    holdsNft: !!(st.holding && st.holding.holds_nft === true),
                    entered: !!(st.room && st.room.entered === true),
                    fresh: view.known && view.fresh
                })
                faucetUrl = String(st.faucet_url || "")
                faucetDefaultUrl = String(st.faucet_default_url || "")
                faucetCustom = st.faucet_custom === true
                if (st.post_copied && st.post_copied.length > 0) {
                    var copied = {}
                    var had = Object.keys(postCopiedFor || {})
                    for (var pc = 0; pc < had.length; pc++) copied[had[pc]] = true
                    for (var pn = 0; pn < st.post_copied.length; pn++) copied[String(st.post_copied[pn])] = true
                    postCopiedFor = copied
                }
                if (st.faucet_claimed === true) {
                    coreFaucetClaimed = true
                    if (st.faucet_claimed_amount && Ui.normalizeDigits(st.faucet_claimed_amount) !== "0") {
                        faucetClaimedAmount = Ui.normalizeDigits(st.faucet_claimed_amount)
                    }
                }
                if (faucetSettingDraft === "" || !faucetCustom) faucetSettingDraft = faucetUrl
                if (st.prover) {
                    proverReady = st.prover.ready === true
                    proverInstallConfigured = st.prover.install_configured === true
                    proverMessage = String(st.prover.message || "")
                }
                if (!usingNamesWallet) checkTxWatch()
            }
            if (onDone) onDone()
        })
    }

    function refreshActiveWalletBalances() {
        var s = ensureSdk()
        if (!walletConnected) {
            if (!usingNamesWallet) refreshCoreStatus(null)
            return
        }
        s.balances(function(list) {
            for (var i = 0; i < list.length; i++) {
                var row = list[i]
                // No number yet (the built-in wallet's first sync): keep what the screen shows.
                if (!row || row.balance === null || row.balance === undefined) continue
                if (row.account_kind === "public") publicBalance = Ui.normalizeDigits(row.balance)
                if (row.account_kind === "private") {
                    privateBalance = Ui.normalizeDigits(row.balance)
                    pendingPrivateBalance = Ui.normalizeDigits(row.pending_native || "0")
                }
            }
            if (usingNamesWallet) { balanceCheckAskedMs = 0; checkTxWatch() }
        }, function() {
            if (usingNamesWallet) balanceCheckAskedMs = 0
            else refreshCoreStatus(null)
        })
    }

    function refreshBalancesAfterFaucet() {
        if (usingNamesWallet) refreshActiveWalletBalances()
        else refreshCoreStatus(null)
    }

    function checkBalanceNow() {
        if (usingNamesWallet && !walletConnected) return
        balanceCheckAskedMs = Date.now()
        refreshBalancesAfterFaucet()
    }

    // ── After a transaction: keep checking until its result shows, then stop ──

    function currentWalletSnapshot() {
        if (!usingNamesWallet && coreView) return coreView
        return Ui.walletSnapshot({
            publicBalance: publicBalance,
            privateBalance: privateBalance,
            pendingPrivate: pendingPrivateBalance,
            holdsNft: holdsNft,
            entered: roomEntered,
            fresh: true
        })
    }

    function watchTx(kind, before) {
        txWatchLine = ""
        txWatch = { kind: kind, before: before || currentWalletSnapshot(), startedMs: Date.now() }
    }

    function checkTxWatch() {
        if (!txWatch) return
        if (!Ui.txLanded(txWatch.kind, txWatch.before, currentWalletSnapshot())) return
        if (txWatch.kind === "faucet" && faucetState === "waiting") {
            faucetState = "arrived"
            faucetLine = Ui.faucetStatusLine(faucetUrl, "arrived", null)
        }
        txWatch = null
        txWatchLine = ""
    }

    function pollWallet() {
        if (txWatch && Date.now() - txWatch.startedMs > Ui.TX_WATCH_LIMIT_MS) {
            if (txWatch.kind === "faucet" && faucetState === "waiting") faucetLine = Ui.TX_WATCH_GAVE_UP_LINE
            txWatch = null
            txWatchLine = Ui.TX_WATCH_GAVE_UP_LINE
            return
        }
        if (txWatch && txWatch.kind === "enter" && !roomLoading) refreshRoomList()
        if (usingNamesWallet) refreshActiveWalletBalances()
        else refreshCoreStatus(null)
    }

    // ── Collection art via logos_pioneers_core.art_pixels (Canvas from RGBA) ─

    function moduleRpcCall(method, params, onDone) {
        var transport = Ui.makeModuleRpcTransport(function(m, pJson, cb) {
            callModule(Ui.CORE_MODULE, "read", [m, pJson], cb, 15000)
        })
        transport(method, params, onDone)
    }

    function loadCollectionArt() {
        artState = "loading"
        artPixels = null
        artError = ""
        artManifestHash = ""
        callModule(Ui.CORE_MODULE, "art_pixels", ["240"], function(raw) {
            var rep = SDK.reply(raw)
            if (rep.ok && rep.value && typeof rep.value.rgba_b64 === "string") {
                var w = Number(rep.value.width || 0)
                var h = Number(rep.value.height || 0)
                var bytes = null
                try {
                    bytes = Verify.b64decode(rep.value.rgba_b64)
                } catch (eB64) {
                    bytes = null
                }
                if (w > 0 && h > 0 && bytes && bytes.length === w * h * 4) {
                    artPixels = { width: w, height: h, bytes: bytes }
                    artManifestHash = String(rep.value.manifest_hash || "")
                    artSourceLabel = String(rep.value.source_label || "LEZ")
                    artCidLoaded = String(rep.value.cid || "")
                    artError = ""
                    artState = "ready"
                    return
                }
                artPixels = null
                artState = "error"
                artError = "The collection picture pixels from LEZ could not be decoded."
                return
            }
            artPixels = null
            artState = "error"
            artError = (rep && rep.error) ? String(rep.error) : "Could not load collection art."
        }, 30000)
    }

    function recordLnsName(bareAccount, displayName) {
        var next = {}
        var keys = Object.keys(lnsNames || {})
        for (var i = 0; i < keys.length; i++) {
            next[keys[i]] = lnsNames[keys[i]]
        }
        next[bareAccount] = displayName
        lnsNames = next
    }

    function lookupLnsReverse(bareAccount, done) {
        var s = ensureSdk()
        var finish = function(name) { if (done) done(name) }
        var fallbackCore = function() {
            callModule(Ui.CORE_MODULE, "reverse", [bareAccount], function(raw) {
                var rep = SDK.reply(raw)
                if (rep.ok && rep.value && (rep.value.display || rep.value.name)) {
                    finish(String(rep.value.display || rep.value.name))
                } else {
                    finish("")
                }
            }, 15000)
        }
        if (s && s.current) {
            s.reverse(bareAccount, function(r) {
                if (r && r.ok) {
                    finish(r.display || r.name || "")
                    return
                }
                if (usingNamesWallet) {
                    fallbackCore()
                } else {
                    finish("")
                }
            })
        } else {
            fallbackCore()
        }
    }

    function resolveRoomEntryNames(entries) {
        Ui.resolveEntryNames(entries, lnsNames, lnsInFlight, lookupLnsReverse, function(acct, display) {
            recordLnsName(acct, display)
        })
    }

    function refreshRoomList() {
        if (!roomProgram) {
            roomEntries = []
            roomError = ""
            return
        }
        roomLoading = true
        roomError = ""
        Ui.loadRoomEntries(moduleRpcCall, roomProgram, function(res) {
            roomLoading = false
            if (res && res.ok) {
                roomEntries = res.entries || []
                roomTotal = res.total || 0
                if (res.initialized === true) roomCountKnown = true
                if (res.cap) roomCap = res.cap
                if (res.firstLine) roomFirstLine = res.firstLine
                roomFull = res.full === true || (roomCap > 0 && roomTotal >= roomCap)
                roomError = ""
                roomLoaded = true
                syncOwnRoomEntry()
                resolveRoomEntryNames(roomEntries)
            } else {
                roomError = (res && res.error) ? String(res.error) : "Could not read the room."
            }
        })
    }

    // ── Connect wallet via SDK (with in-app approval for built-in wallet) ────

    function connectWalletForAction(reason, onConnected) {
        var s = ensureSdk()
        if (walletConnected && activePublicAccount !== "") {
            onConnected()
            return
        }
        // One approval runs the action once. The approve button (approvePendingAccess) and the connect
        // "done" callback both report the same approval; one claim press made two claims before (2026-12-17).
        var fired = false
        var runOnce = function() {
            if (fired) return
            fired = true
            onConnected()
        }
        s.connect(reason, {}, {
            waiting: function(req) {
                if (!usingNamesWallet && req && req.request) {
                    pendingAccessRequest = {
                        id: req.request,
                        reason: reason,
                        onApproved: runOnce
                    }
                    // Built-in wallet: pressing the step button IS the approval (no surprise auth sheet).
                    approvePendingAccess()
                }
            },
            done: function(req) {
                if (req && req.state === "approved") {
                    pendingAccessRequest = null
                    refreshActiveWalletBalances()
                    runOnce()
                }
            },
            failed: function(err) {
                walletProblem = String((err && err.error) || "Could not connect wallet.")
            }
        })
    }

    function approvePendingAccess() {
        if (!pendingAccessRequest) return
        var req = pendingAccessRequest
        pendingAccessRequest = null
        callModule(Ui.CORE_MODULE, "approve_request", [req.id, ""], function(raw) {
            var res = SDK.reply(raw)
            if (res.ok) {
                ensureSdk().check({}, function() {
                    refreshActiveWalletBalances()
                    if (req.onApproved) req.onApproved()
                })
            } else {
                walletProblem = res.error
            }
        })
    }

    function rejectPendingAccess() {
        if (!pendingAccessRequest) return
        var id = pendingAccessRequest.id
        pendingAccessRequest = null
        callModule(Ui.CORE_MODULE, "reject_request", [id], function() {})
    }

    // ── Faucet claim (active wallet's public account -> /faucet/pioneers) ────

    function requestTestLez() {
        if (faucetUrl === "") {
            faucetState = "error"
            faucetLine = "The faucet isn't set up yet."
            return
        }
        var target = faucetFieldAddress.trim() || activePublicAccount
        if (target === "") {
            faucetState = "error"
            faucetLine = "Connect your wallet first so we have your public address."
            return
        }
        faucetState = "asking"
        faucetLine = Ui.faucetStatusLine(faucetUrl, "asking", null)
        var before = currentWalletSnapshot()
        var payload = JSON.stringify({ url: faucetUrl, account: target })
        callModule(Ui.CORE_MODULE, "faucet", [payload], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true) {
                faucetRequestedOnce = true
                markFaucetClaimed(target, res.amount)
                faucetState = "waiting"
                faucetLine = Ui.faucetStatusLine(faucetUrl, "waiting", res)
                watchTx("faucet", before)
                refreshBalancesAfterFaucet()
            } else {
                faucetState = "error"
                faucetLine = String((res && res.error) || "Could not claim from the faucet.")
            }
        }, 25000)
    }

    function saveCustomFaucetUrl() {
        var check = Ui.validateFaucetUrl(faucetSettingDraft)
        if (!check.ok) {
            faucetSettingLine = check.error
            return
        }
        callModule(Ui.CORE_MODULE, "set_faucet_url", [check.url], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true) {
                faucetUrl = String(res.faucet_url || "")
                faucetCustom = res.custom === true
                faucetSettingDraft = faucetUrl
                faucetSettingLine = "Using " + faucetUrl
            } else {
                faucetSettingLine = String((res && res.error) || "Could not save faucet address.")
            }
        })
    }

    function resetDefaultFaucetUrl() {
        callModule(Ui.CORE_MODULE, "set_faucet_url", [""], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true) {
                faucetUrl = String(res.faucet_url || "")
                faucetCustom = false
                faucetSettingDraft = faucetUrl
                faucetSettingLine = faucetUrl !== "" ? ("Reset to " + faucetUrl) : "Reset to default."
            }
        })
    }

    // ── Claim your Pioneer (via SDK propose_private_call) ────────────────────

    function startClaim() {
        claimIsProblem = false
        claimOfferBuiltin = false
        claimStartedNeedsShield = claimNeedsShieldNow
        claimLastPartId = ""
        claimPartStartedMs = Date.now()
        claimElapsedSeconds = 0
        activeClaimReq = null
        connectWalletForAction("Claim a free Logos Pioneers NFT into your private account", function() {
            if (!activePrivateAccount) {
                claimIsProblem = true
                claimLine = "No private account was shared by this wallet."
                activeClaimReq = { state: "failed", phase: claimStartedNeedsShield ? "shield" : "prove", error: claimLine }
                if (usingNamesWallet) claimOfferBuiltin = true
                return
            }
            claimBusy = true
            claimLine = "Preparing your claim…"
            claimAttempt = claimAttempt + 1
            var attempt = claimAttempt
            var callObj = Ui.buildClaimPrivateCall(currentConfigObject())
            var privId = "Private/" + Ui.stripAccountPrefix(activePrivateAccount)
            ensureSdk().proposePrivateCall(privId, callObj, "Claim a free Logos Pioneers NFT", {
                sent: function(req) {
                    if (attempt !== claimAttempt) return
                    activeClaimReq = req
                    syncClaimPartTimer(req)
                    claimLine = Ui.claimStatusLine(req, usingNamesWallet)
                    if (!usingNamesWallet && req && req.state === "pending") {
                        pendingClaimRequest = req
                        // Built-in wallet: pressing "Claim my Pioneer" IS the approval (summary is inline).
                        approveClaimSheet()
                    }
                },
                update: function(req) {
                    if (attempt !== claimAttempt) return
                    activeClaimReq = req
                    syncClaimPartTimer(req)
                    claimLine = Ui.claimStatusLine(req, usingNamesWallet)
                },
                done: function(req) {
                    if (attempt !== claimAttempt) return
                    activeClaimReq = req
                    pendingClaimRequest = null
                    claimBusy = false
                    claimLine = req.state === "done" ? Ui.CLAIM_DONE_LINE : Ui.claimStatusLine(req, usingNamesWallet)
                    claimIsProblem = req.state !== "done"
                    if (req.state === "done") {
                        watchTx("claim")
                        holdsNft = true
                        inspectStepId = ""
                        refreshCoreStatus(null)
                        refreshActiveWalletBalances()
                    } else if (usingNamesWallet) {
                        claimOfferBuiltin = true
                    }
                },
                failed: function(err) {
                    if (attempt !== claimAttempt) return
                    pendingClaimRequest = null
                    claimBusy = false
                    claimIsProblem = true
                    claimLine = String((err && err.error) || "Could not start claim.")
                    activeClaimReq = {
                        state: "failed",
                        phase: claimLastPartId !== "" ? claimLastPartId : (claimStartedNeedsShield ? "shield" : "prove"),
                        error: claimLine
                    }
                    if (usingNamesWallet) claimOfferBuiltin = true
                }
            })
        })
    }

    function approveClaimSheet() {
        if (!pendingClaimRequest) return
        var id = pendingClaimRequest.request
        var attempt = claimAttempt
        pendingClaimRequest = null
        claimLine = claimStartedNeedsShield ? "Moving LEZ to your private account…" : "Proving your claim on this computer…"
        callModule(Ui.CORE_MODULE, "approve_request", [id, ""], function(raw) {
            if (attempt !== claimAttempt) return
            var res = SDK.reply(raw)
            if (!res.ok) {
                claimBusy = false
                claimIsProblem = true
                claimLine = res.error
                activeClaimReq = {
                    state: "failed",
                    phase: claimLastPartId !== "" ? claimLastPartId : (claimStartedNeedsShield ? "shield" : "prove"),
                    error: res.error
                }
            } else if (res.value) {
                activeClaimReq = res.value
                syncClaimPartTimer(res.value)
                claimLine = Ui.claimStatusLine(res.value, usingNamesWallet)
            }
        })
    }

    function rejectClaimSheet() {
        if (!pendingClaimRequest) return
        var id = pendingClaimRequest.request
        pendingClaimRequest = null
        claimBusy = false
        claimLine = "You declined the claim. Nothing was sent."
        callModule(Ui.CORE_MODULE, "reject_request", [id], function() {})
    }

    // ── Enter the room (separate SDK membership proof + Room::Act call) ──────

    function startEnterRoom() {
        enterIsProblem = false
        enterOfferBuiltin = false
        if (!roomOpen) {
            enterLine = roomSoonLine
            return
        }
        if (!messageCheck.ok) {
            enterIsProblem = true
            enterLine = messageCheck.error
            return
        }
        activeProofReq = null
        activeEnterReq = null
        enterLastPartId = ""
        enterPartStartedMs = Date.now()
        enterElapsedSeconds = 0
        connectWalletForAction("Enter the Logos Pioneers room with your public account", function() {
            enterBusy = true
            enterLine = "Preparing membership proof…"
            var reqObj = Ui.buildMembershipProofRequest(currentConfigObject(), activePublicAccount, roomMessage)
            ensureSdk().call("request_membership_proof", [JSON.stringify(reqObj)], function(val) {
                activeProofReq = val
                syncEnterPartTimer(val, null)
                enterLine = Ui.enterStatusLine(val, null, usingNamesWallet)
                if (!usingNamesWallet && val && val.request) {
                    pendingProofMessage = roomMessage
                    pendingProofRequest = val
                    // Built-in wallet: pressing "Prove and enter" IS the approval (summary is inline).
                    approveProofAndEnterSheet()
                } else {
                    ensureSdk().open()
                }
            }, function(err) {
                enterBusy = false
                enterIsProblem = true
                var msg = String((err && err.error) || "Could not request membership proof.")
                if (usingNamesWallet && Ui.isOnchainProofUnsupported(msg)) {
                    enterLine = "Names Wallet doesn't support on-chain membership proofs yet. Switch to the built-in wallet to prove and enter the room."
                    enterOfferBuiltin = true
                } else {
                    enterLine = msg
                    if (usingNamesWallet) enterOfferBuiltin = true
                }
                activeProofReq = { state: "failed", status: { state: "failed", plain_message: enterLine } }
            })
        })
    }

    function approveProofAndEnterSheet() {
        if (!pendingProofRequest) return
        var id = pendingProofRequest.request
        pendingProofRequest = null
        enterLine = "Proving that you hold a Pioneer, without showing which account…"
        callModule(Ui.CORE_MODULE, "approve_request", [id, ""], function(raw) {
            var res = SDK.reply(raw)
            if (!res.ok) {
                enterBusy = false
                enterIsProblem = true
                enterLine = res.error
                activeProofReq = { state: "failed", status: { state: "failed", plain_message: res.error } }
            } else if (res.value) {
                activeProofReq = res.value
                syncEnterPartTimer(res.value, activeEnterReq)
                enterLine = Ui.enterStatusLine(res.value, activeEnterReq, usingNamesWallet)
            }
        })
    }

    function declineProofSheet() {
        if (!pendingProofRequest) return
        var id = pendingProofRequest.request
        pendingProofRequest = null
        activeProofReq = null
        enterBusy = false
        enterLine = "You declined the proof. Nothing was sent."
        callModule(Ui.CORE_MODULE, "reject_request", [id], function() {})
    }

    function pollMembershipProof() {
        if (!activeProofReq || !activeProofReq.request) return
        ensureSdk().call("membership_proof_status", [activeProofReq.request], function(val) {
            activeProofReq = val
            syncEnterPartTimer(val, activeEnterReq)
            enterLine = Ui.enterStatusLine(val, activeEnterReq, usingNamesWallet)
            var st = val && val.status ? String(val.status.state || "") : ""
            if (st === "ready" && val.status.proof && val.status.proof.slot) {
                var slotHex = String(val.status.proof.slot)
                activeProofReq = null
                submitRoomEnterCall(slotHex, pendingProofMessage || roomMessage)
            } else if (st === "failed" || st === "rejected" || st === "cancelled" || st === "expired") {
                enterBusy = false
                enterIsProblem = st === "failed"
            }
        }, function(err) {
            enterLine = String((err && err.error) || "Waiting for proof status…")
        })
    }

    function submitRoomEnterCall(slotHex, message) {
        var callSpec
        try {
            callSpec = Ui.buildRoomEnterCall(currentConfigObject(), slotHex, message)
        } catch (eEnc) {
            enterBusy = false
            enterIsProblem = true
            enterLine = String(eEnc)
            activeEnterReq = { state: "failed", phase: "post", error: enterLine }
            return
        }
        enterLine = "Sending your room entry…"
        ensureSdk().proposeCall(callSpec.programId, callSpec.accountsJson, callSpec.instructionHex, callSpec.summary, {
            sent: function(req) {
                activeEnterReq = req
                syncEnterPartTimer(null, req)
                enterLine = Ui.enterStatusLine(null, req, usingNamesWallet)
                // User already approved inline in Step 3.
                if (!usingNamesWallet && req && req.state === "pending" && req.request) {
                    callModule(Ui.CORE_MODULE, "approve_request", [req.request, ""], function() {})
                }
            },
            update: function(req) {
                activeEnterReq = req
                syncEnterPartTimer(null, req)
                enterLine = Ui.enterStatusLine(null, req, usingNamesWallet)
            },
            done: function(req) {
                activeEnterReq = req
                syncEnterPartTimer(null, req)
                enterBusy = false
                enterLine = Ui.enterStatusLine(null, req, usingNamesWallet)
                enterIsProblem = req.state !== "done"
                if (req.state === "done") {
                    watchTx("enter")
                    roomEntered = true
                    inspectStepId = ""
                    if (req.result && req.result.number) myEntryNumber = Number(req.result.number)
                    if (req.result && req.result.message !== undefined) myEntryMessage = String(req.result.message || "")
                    else myEntryMessage = pendingProofMessage !== "" ? pendingProofMessage : roomMessage
                    if (req.result && req.result.block_time_ms) myEntryDate = Ui.formatUtcDate(req.result.block_time_ms)
                    if (req.result && req.result.block_id) myEntryBlockId = Number(req.result.block_id)
                    else if (req.block) myEntryBlockId = Number(req.block)
                    refreshRoomList()
                    refreshCoreStatus(null)
                    refreshActiveWalletBalances()
                }
            },
            failed: function(err) {
                enterBusy = false
                enterIsProblem = true
                enterLine = String((err && err.error) || "Could not enter the room.")
                activeEnterReq = { state: "failed", phase: "post", error: enterLine }
            }
        })
    }

    function startInstallProver() {
        installingProver = true
        installLine = "Downloading and checking the proving tools…"
        callModule(Ui.CORE_MODULE, "start", ["install", "{}"], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true && res.job_id) {
                installJobId = String(res.job_id)
            } else {
                installingProver = false
                installLine = String((res && res.error) || "Prover download is not configured yet.")
            }
        })
    }

    function pollInstallJob() {
        if (!installJobId) return
        callModule(Ui.CORE_MODULE, "job", [installJobId], function(raw) {
            var res = parseJson(raw)
            if (!res || res.ok !== true) return
            installLine = String(res.words || "")
            if (res.state !== "running") {
                installingProver = false
                installJobId = ""
                refreshCoreStatus(null)
            }
        })
    }

    Component.onCompleted: startUp()

    // ── Layout (left-aligned shared kit column, never centred) ───────────────

    Rectangle {
        anchors.fill: parent
        color: look.slate
    }

    Flickable {
        id: flick
        anchors.fill: parent
        contentWidth: width
        contentHeight: mainCol.implicitHeight + look.edge * 2
        clip: true

        ColumnLayout {
            id: mainCol
            x: look.edge
            y: look.edge
            width: Math.max(320, Math.min(look.pageWidth, flick.width - look.edge * 2))
            spacing: 22

            // 1. Header + active wallet indicator + collection art
            PageHeader {
                look: root.look
                title: "Logos Pioneers"
                sentence: "Claim a free Logos Pioneers NFT, then enter the room. Posting order is bragging order."
                network: root.networkLabel
                networkDetail: Ui.walletBadgeLine(root.activeWalletModule)
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 12
                visible: root.usingNamesWallet || (root.namesWalletAvailable && Ui.NAMES_WALLET_CAN_CLAIM)

                Text {
                    textFormat: Text.PlainText
                    text: Ui.walletBadgeLine(root.activeWalletModule)
                    color: look.dim
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                }

                Action {
                    look: root.look
                    visible: root.usingNamesWallet
                    label: "Use built-in wallet"
                    enabledNow: !root.anyBusy
                    onPressed: root.selectWalletModule(Ui.CORE_MODULE)
                }

                Action {
                    look: root.look
                    visible: !root.usingNamesWallet && root.namesWalletAvailable && Ui.NAMES_WALLET_CAN_CLAIM
                    label: "Use Names Wallet"
                    enabledNow: !root.anyBusy
                    onPressed: root.selectWalletModule(Ui.NAMES_MODULE)
                }
            }

            // Step bar (fixed height; shape + weight + word — never colour alone)
            Rectangle {
                id: stepBarCard
                Layout.fillWidth: true
                Layout.preferredHeight: 68
                implicitHeight: 68
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                RowLayout {
                    anchors { fill: parent; leftMargin: 10; rightMargin: 10; topMargin: 8; bottomMargin: 8 }
                    spacing: 4

                    Repeater {
                        model: root.stepsModel.steps
                        delegate: RowLayout {
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            Layout.preferredWidth: index === 1 ? 190 : (index === 2 ? 155 : (index === 0 ? 150 : 125))
                            spacing: 4

                            readonly property bool isNow: modelData.state === "now"
                            readonly property bool isDone: modelData.state === "done"
                            readonly property bool isLater: modelData.state === "later"

                            Text {
                                textFormat: Text.PlainText
                                visible: index > 0
                                text: "·"
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(15)
                                font.weight: Font.Bold
                                Layout.alignment: Qt.AlignVCenter
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                radius: 6
                                color: isNow ? look.raised : "transparent"
                                border.width: isNow ? 1 : 0
                                border.color: look.brass

                                ColumnLayout {
                                    anchors { fill: parent; leftMargin: 8; rightMargin: 8; topMargin: 4; bottomMargin: 4 }
                                    spacing: 2

                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        text: root.stepGlyph(modelData.state) + " " + modelData.number + " " + modelData.title
                                        color: isNow ? look.ink : (isDone ? look.ink : look.dim)
                                        opacity: isLater ? 0.65 : 1.0
                                        font.family: look.sans
                                        font.pixelSize: look.px(12)
                                        font.weight: isNow ? Font.Bold : Font.Normal
                                        elide: Text.ElideRight
                                    }

                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        text: modelData.state
                                        color: isNow ? look.brass : (isDone ? look.good : look.dim)
                                        opacity: isLater ? 0.65 : 1.0
                                        font.family: look.sans
                                        font.pixelSize: look.px(11)
                                        font.weight: isNow ? Font.Bold : Font.DemiBold
                                    }
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    enabled: isDone
                                    cursorShape: isDone ? Qt.PointingHandCursor : Qt.ArrowCursor
                                    onClicked: root.toggleInspectStep(modelData.id)
                                }
                            }
                        }
                    }
                }
            }

            // Your Pioneer: the item card, laid out like the Names Wallet item page (picture, title, privacy
            // line, labelled facts, what to do next). Its height follows its facts; the picture stays 240.
            Rectangle {
                id: artCard
                Layout.fillWidth: true
                implicitHeight: artCol.implicitHeight + 28
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                ColumnLayout {
                    id: artCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                    spacing: 10

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 18

                        Item {
                            Layout.alignment: Qt.AlignTop
                            Layout.preferredWidth: 240
                            Layout.preferredHeight: 240
                            implicitWidth: 240
                            implicitHeight: 240

                            Canvas {
                                id: artCanvas
                                visible: root.artState === "ready" && root.artPixels !== null
                                anchors.fill: parent
                                onVisibleChanged: if (visible) requestPaint()
                                onWidthChanged: if (visible) requestPaint()
                                onHeightChanged: if (visible) requestPaint()
                                Connections {
                                    target: root
                                    function onArtPixelsChanged() { artCanvas.requestPaint() }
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

                            Rectangle {
                                visible: root.artState !== "ready" || root.artPixels === null
                                anchors.fill: parent
                                radius: 6
                                color: look.slate
                                border.width: 1
                                border.color: look.line

                                ColumnLayout {
                                    id: artFallbackCol
                                    anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 16 }
                                    spacing: 8

                                    Text {
                                        textFormat: Text.PlainText
                                        visible: root.artState === "loading"
                                        text: "Loading Logos Pioneers collection picture from LEZ…"
                                        color: look.dim
                                        font.family: look.sans
                                        font.pixelSize: look.px(14)
                                        wrapMode: Text.Wrap
                                        Layout.fillWidth: true
                                    }

                                    Text {
                                        textFormat: Text.PlainText
                                        visible: root.artState === "error"
                                        text: Ui.ART_ERROR_LINE
                                        color: look.dim
                                        font.family: look.sans
                                        font.pixelSize: look.px(14)
                                        wrapMode: Text.Wrap
                                        Layout.fillWidth: true
                                    }

                                    Link {
                                        look: root.look
                                        visible: root.artState === "error"
                                        text: "Try again"
                                        onPressed: root.loadCollectionArt()
                                    }
                                }
                            }
                        }

                        ColumnLayout {
                            id: itemDetails
                            Layout.alignment: Qt.AlignTop
                            Layout.fillWidth: true
                            spacing: 8

                            Text {
                                textFormat: Text.PlainText
                                text: root.itemView.title
                                color: look.ink
                                font.family: look.sans
                                font.weight: Font.DemiBold
                                font.pixelSize: look.px(28)
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                            }
                            Text {
                                textFormat: Text.PlainText
                                visible: text !== ""
                                text: root.itemView.privacy
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(15)
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                            }

                            // Labelled facts, as on the Names Wallet item page: label left, value beside it.
                            Repeater {
                                model: root.itemView.facts
                                delegate: RowLayout {
                                    required property var modelData
                                    Layout.fillWidth: true
                                    Layout.topMargin: 2
                                    spacing: 12
                                    Text {
                                        textFormat: Text.PlainText
                                        text: modelData.label
                                        color: look.dim
                                        font.family: look.sans
                                        font.weight: Font.Medium
                                        font.pixelSize: look.px(18)
                                        Layout.preferredWidth: look.px(120)
                                        Layout.minimumWidth: look.px(120)
                                        Layout.alignment: Qt.AlignTop
                                        wrapMode: Text.WordWrap
                                    }
                                    Text {
                                        textFormat: Text.PlainText
                                        text: modelData.value
                                        color: look.ink
                                        font.family: look.sans
                                        font.weight: Font.Medium
                                        font.pixelSize: look.px(18)
                                        Layout.fillWidth: true
                                        Layout.alignment: Qt.AlignTop
                                        wrapMode: Text.Wrap
                                        maximumLineCount: 4
                                        elide: Text.ElideRight
                                    }
                                }
                            }

                            // Before you enter: the one next step, said once.
                            Text {
                                textFormat: Text.PlainText
                                visible: text !== ""
                                text: root.itemView.next
                                color: look.ink
                                font.family: look.sans
                                font.weight: Font.DemiBold
                                font.pixelSize: look.px(18)
                                Layout.fillWidth: true
                                Layout.topMargin: 6
                                wrapMode: Text.Wrap
                            }

                            // Once you have entered: share it, or see your entry in the room.
                            Flow {
                                visible: root.itemView.entered === true
                                Layout.fillWidth: true
                                Layout.topMargin: 6
                                spacing: 14
                                Action {
                                    look: root.look
                                    label: (root.copyFeedback !== "" && root.copyFeedbackFor === "card-share") ? "Copied" : "Copy post for X"
                                    enabledNow: root.shareText !== ""
                                    onPressed: root.copyPost("card-share")
                                }
                                Link {
                                    look: root.look
                                    height: 38
                                    verticalAlignment: Text.AlignVCenter
                                    text: "Show my room entry"
                                    onPressed: root.showOwnEntry()
                                }
                            }
                            Text {
                                textFormat: Text.PlainText
                                visible: root.copyFeedback !== "" && root.copyFeedbackFor === "card-share"
                                text: "Copied. Paste it into X: it names no number and no account."
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }
            }

            // Not deployed / prover-missing notices
            Rectangle {
                visible: root.deployedKnown && !root.deployed
                Layout.fillWidth: true
                implicitHeight: notDepText.implicitHeight + 24
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                Text {
                    id: notDepText
                    textFormat: Text.PlainText
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                    text: "Logos Pioneers isn't deployed on this network yet. Program IDs will be filled in once the Mint and Room programs are deployed."
                    color: look.ink
                    font.family: look.sans
                    font.pixelSize: look.px(15)
                    wrapMode: Text.Wrap
                }
            }

            Rectangle {
                visible: !root.usingNamesWallet && !root.proverReady && root.proverMessage !== ""
                Layout.fillWidth: true
                implicitHeight: proverCol.implicitHeight + 24
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                ColumnLayout {
                    id: proverCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                    spacing: 10

                    Text {
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        text: root.proverMessage
                        color: look.alarm
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    Action {
                        look: root.look
                        visible: root.proverInstallConfigured
                        label: "Install proving tools"
                        busyLabel: "Installing…"
                        working: root.installingProver
                        changes: true
                        busy: root.anyBusy
                        onPressed: root.startInstallProver()
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.installLine !== ""
                        Layout.fillWidth: true
                        text: root.installLine
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }
                }
            }

            // ── Step 1: Get test LEZ ─────────────────────────────────────────
            Rectangle {
                id: step1Card
                readonly property bool isNow: root.stepFaucet.state === "now"
                readonly property bool isDone: root.stepFaucet.state === "done"
                readonly property bool isInspecting: isDone && root.inspectStepId === "faucet"
                readonly property bool isOpen: isNow || isInspecting
                Layout.fillWidth: true
                implicitHeight: isOpen ? (step1OpenCol.implicitHeight + 32) : (step1CollapsedRow.implicitHeight + 24)
                radius: 8
                color: look.card
                border.width: isNow ? 2 : 1
                border.color: isNow ? look.brass : look.line

                // Collapsed done line (clickable to inspect)
                RowLayout {
                    id: step1CollapsedRow
                    visible: !step1Card.isOpen
                    anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 16; rightMargin: 16 }
                    spacing: 10

                    Text {
                        textFormat: Text.PlainText
                        text: root.stepGlyph(root.stepFaucet.state)
                        color: look.good
                        font.family: look.sans
                        font.pixelSize: look.px(16)
                        font.weight: Font.Bold
                    }

                    Text {
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        text: "Step 1 · done · " + root.stepFaucet.line
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    Text {
                        textFormat: Text.PlainText
                        text: "View"
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(13)
                        font.weight: Font.DemiBold
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    visible: !step1Card.isOpen && step1Card.isDone
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.toggleInspectStep("faucet")
                }

                ColumnLayout {
                    id: step1OpenCol
                    visible: step1Card.isOpen
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 12

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Text {
                            textFormat: Text.PlainText
                            text: root.stepGlyph(root.stepFaucet.state)
                            color: step1Card.isNow ? look.brass : look.good
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.Bold
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: "Step 1 · Get test LEZ"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(19)
                            font.weight: Font.Bold
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: step1Card.isNow
                            text: "now"
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            font.weight: Font.Bold
                        }

                        Link {
                            look: root.look
                            visible: step1Card.isInspecting
                            text: "Hide"
                            onPressed: root.toggleInspectStep("faucet")
                        }
                    }

                    // Read-only view when re-opening a done Step 1
                    Text {
                        textFormat: Text.PlainText
                        visible: step1Card.isInspecting
                        Layout.fillWidth: true
                        text: root.faucetClaimedNow ? Ui.faucetClaimedLine(root.faucetClaimedAmount) : root.stepFaucet.line
                        color: look.good
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    FactRow {
                        look: root.look
                        visible: step1Card.isInspecting && root.faucetFieldAddress !== ""
                        key: "Funded account"
                        value: root.faucetFieldAddress
                        monospace: true
                    }

                    // Active Step 1 controls
                    Text {
                        textFormat: Text.PlainText
                        visible: step1Card.isNow && !root.faucetClaimedNow
                        Layout.fillWidth: true
                        text: root.faucetUrl === ""
                            ? "The faucet isn't set up yet."
                            : "Each account can claim 25,000,000 test LEZ once from the Logos Pioneers faucet."
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    Field {
                        id: faucetAddressField
                        visible: step1Card.isNow
                        look: root.look
                        Layout.fillWidth: true
                        code: true
                        hint: "Public initial key or account address"
                        text: root.faucetFieldAddress
                        onTextChanged: if (text !== root.faucetFieldAddress) root.faucetFieldAddress = text
                    }

                    RowLayout {
                        spacing: 12
                        visible: step1Card.isNow && (!root.faucetClaimedNow || root.faucetState === "waiting")

                        Action {
                            look: root.look
                            visible: !root.faucetClaimedNow
                            strong: true
                            label: "Claim test LEZ"
                            busyLabel: "Asking the faucet…"
                            working: root.faucetState === "asking"
                            enabledNow: root.faucetUrl !== "" && root.faucetFieldAddress.trim() !== "" && !root.faucetClaimedNow && root.balancesKnown
                            onPressed: root.requestTestLez()
                        }

                        Action {
                            look: root.look
                            label: "Refresh balance"
                            busyLabel: "Checking…"
                            working: root.balanceCheckAskedMs > 0
                            onPressed: root.checkBalanceNow()
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: step1Card.isNow && root.faucetLine !== ""
                        Layout.fillWidth: true
                        text: root.faucetLine
                        color: root.faucetState === "error" ? look.alarm : (root.faucetState === "arrived" ? look.good : look.ink)
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }
                }
            }

            // ── Step 2: Claim your Pioneer ───────────────────────────────────
            Rectangle {
                id: step2Card
                readonly property bool isNow: root.stepClaim.state === "now"
                readonly property bool isDone: root.stepClaim.state === "done"
                readonly property bool isLater: root.stepClaim.state === "later"
                readonly property bool isInspecting: isDone && root.inspectStepId === "claim"
                readonly property bool isOpen: isNow || isInspecting
                Layout.fillWidth: true
                implicitHeight: isOpen ? (step2OpenCol.implicitHeight + 32) : (step2CollapsedRow.implicitHeight + 24)
                radius: 8
                color: look.card
                border.width: isNow ? 2 : 1
                border.color: isNow ? look.brass : look.line
                opacity: isLater ? 0.72 : 1.0

                // Collapsed done or later line
                RowLayout {
                    id: step2CollapsedRow
                    visible: !step2Card.isOpen
                    anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 16; rightMargin: 16 }
                    spacing: 10

                    Text {
                        textFormat: Text.PlainText
                        text: root.stepGlyph(root.stepClaim.state)
                        color: step2Card.isDone ? look.good : look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(16)
                        font.weight: step2Card.isDone ? Font.Bold : Font.Normal
                    }

                    Text {
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        text: step2Card.isDone
                            ? ("Step 2 · done · " + root.stepClaim.line)
                            : ("Step 2 · Claim your Pioneer · " + root.stepClaim.line)
                        color: step2Card.isDone ? look.ink : look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: step2Card.isDone
                        text: "View"
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(13)
                        font.weight: Font.DemiBold
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    visible: !step2Card.isOpen && step2Card.isDone
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.toggleInspectStep("claim")
                }

                ColumnLayout {
                    id: step2OpenCol
                    visible: step2Card.isOpen
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 12

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Text {
                            textFormat: Text.PlainText
                            text: root.stepGlyph(root.stepClaim.state)
                            color: step2Card.isNow ? look.brass : look.good
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.Bold
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: "Step 2 · Claim your Pioneer"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(19)
                            font.weight: Font.Bold
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: step2Card.isNow
                            text: "now"
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            font.weight: Font.Bold
                        }

                        Link {
                            look: root.look
                            visible: step2Card.isInspecting
                            text: "Hide"
                            onPressed: root.toggleInspectStep("claim")
                        }
                    }

                    // Read-only view when re-opening a done Step 2
                    Text {
                        textFormat: Text.PlainText
                        visible: step2Card.isInspecting
                        Layout.fillWidth: true
                        text: Ui.CLAIM_DONE_LINE
                        color: look.good
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    // Active Step 2 checklist (becomes live progress while running)
                    Rectangle {
                        visible: step2Card.isNow
                        Layout.fillWidth: true
                        implicitHeight: claimPartsCol.implicitHeight + 24
                        radius: 6
                        color: look.raised
                        border.width: 1
                        border.color: look.line

                        ColumnLayout {
                            id: claimPartsCol
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                            spacing: 10

                            Repeater {
                                model: root.claimPartsList
                                delegate: ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 3

                                    readonly property bool partRun: modelData.state === "running"
                                    readonly property bool partDone: modelData.state === "done"
                                    readonly property bool partFail: modelData.state === "failed"

                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: 8

                                        Text {
                                            textFormat: Text.PlainText
                                            text: root.partGlyph(modelData.state)
                                            color: partFail ? look.alarm : (partDone ? look.good : (partRun ? look.brass : look.dim))
                                            font.family: look.sans
                                            font.pixelSize: look.px(14)
                                            font.weight: Font.Bold
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            Layout.fillWidth: true
                                            text: root.partLetter(index) + " " + modelData.title
                                            color: partFail ? look.alarm : (partRun ? look.ink : (partDone ? look.ink : look.dim))
                                            font.family: look.sans
                                            font.pixelSize: look.px(14)
                                            font.weight: partRun ? Font.Bold : Font.Normal
                                            wrapMode: Text.Wrap
                                        }
                                    }

                                    Text {
                                        textFormat: Text.PlainText
                                        visible: modelData.line !== ""
                                        Layout.fillWidth: true
                                        Layout.leftMargin: 22
                                        text: modelData.line
                                        color: partFail ? look.alarm : (partDone ? look.good : (partRun ? look.brass : look.dim))
                                        font.family: look.sans
                                        font.pixelSize: look.px(13)
                                        font.weight: partRun || partFail ? Font.DemiBold : Font.Normal
                                        wrapMode: Text.Wrap
                                    }
                                }
                            }
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: step2Card.isNow
                        Layout.fillWidth: true
                        text: root.claimSummary.keepOpenNote
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        font.weight: Font.DemiBold
                        wrapMode: Text.Wrap
                    }

                    // Inline what-becomes-public / what-stays-private summary (replaces surprise approval sheet)
                    Rectangle {
                        visible: step2Card.isNow
                        Layout.fillWidth: true
                        implicitHeight: claimTransCol.implicitHeight + 20
                        radius: 6
                        color: look.slate
                        border.width: 1
                        border.color: look.line

                        ColumnLayout {
                            id: claimTransCol
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
                            spacing: 6

                            Text {
                                textFormat: Text.PlainText
                                text: "What becomes public"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                font.weight: Font.DemiBold
                            }

                            Repeater {
                                model: root.claimSummary.whatBecomesPublic
                                delegate: Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: "• " + modelData
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(13)
                                    wrapMode: Text.Wrap
                                }
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.topMargin: 4
                                text: "What stays private"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                font.weight: Font.DemiBold
                            }

                            Repeater {
                                model: root.claimSummary.whatStaysPrivate
                                delegate: Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: "• " + modelData
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(13)
                                    wrapMode: Text.Wrap
                                }
                            }
                        }
                    }

                    // Faucet funds still arriving helper
                    RowLayout {
                        visible: step2Card.isNow && root.faucetClaimedNow && !root.canAffordClaimNow
                        Layout.fillWidth: true
                        spacing: 10

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: "Waiting for your test LEZ to arrive (about a minute)."
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            label: "Refresh balance"
                            busyLabel: "Checking…"
                            working: root.balanceCheckAskedMs > 0
                            onPressed: root.checkBalanceNow()
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: step2Card.isNow && root.claimPrereq !== "" && !(root.faucetClaimedNow && !root.canAffordClaimNow)
                        Layout.fillWidth: true
                        text: root.claimPrereq
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    RowLayout {
                        visible: step2Card.isNow
                        spacing: 10

                        Action {
                            look: root.look
                            strong: true
                            label: root.claimIsProblem ? "Try again" : "Claim my Pioneer"
                            busyLabel: "Claiming…"
                            working: root.claimBusy
                            changes: true
                            busy: root.anyBusy
                            enabledNow: root.deployed && !root.holdsNft && root.canAffordClaimNow && (root.usingNamesWallet || root.proverReady)
                            onPressed: root.startClaim()
                        }

                        Action {
                            look: root.look
                            visible: root.claimOfferBuiltin && root.usingNamesWallet
                            label: "Use built-in wallet"
                            onPressed: root.selectWalletModule(Ui.CORE_MODULE)
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: step2Card.isNow && root.usingNamesWallet && root.claimLine !== ""
                        Layout.fillWidth: true
                        text: root.claimLine
                        color: root.claimIsProblem ? look.alarm : look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }
                }
            }

            // ── Step 3: Enter the room ───────────────────────────────────────
            Rectangle {
                id: step3Card
                readonly property bool isNow: root.stepEnter.state === "now"
                readonly property bool isDone: root.stepEnter.state === "done"
                readonly property bool isLater: root.stepEnter.state === "later"
                readonly property bool isInspecting: isDone && root.inspectStepId === "enter"
                readonly property bool isOpen: isNow || isInspecting
                Layout.fillWidth: true
                implicitHeight: isOpen ? (step3OpenCol.implicitHeight + 32) : (step3CollapsedRow.implicitHeight + 24)
                radius: 8
                color: look.card
                border.width: isNow ? 2 : 1
                border.color: isNow ? look.brass : look.line
                opacity: isLater ? 0.72 : 1.0

                // Collapsed done or later line
                RowLayout {
                    id: step3CollapsedRow
                    visible: !step3Card.isOpen
                    anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 16; rightMargin: 16 }
                    spacing: 10

                    Text {
                        textFormat: Text.PlainText
                        text: root.stepGlyph(root.stepEnter.state)
                        color: step3Card.isDone ? look.good : look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(16)
                        font.weight: step3Card.isDone ? Font.Bold : Font.Normal
                    }

                    Text {
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        text: step3Card.isDone
                            ? ("Step 3 · done · " + root.stepEnter.line)
                            : ("Step 3 · Enter the room · " + root.stepEnter.line)
                        color: step3Card.isDone ? look.ink : look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: step3Card.isDone
                        text: "View"
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(13)
                        font.weight: Font.DemiBold
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    visible: !step3Card.isOpen && step3Card.isDone
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.toggleInspectStep("enter")
                }

                ColumnLayout {
                    id: step3OpenCol
                    visible: step3Card.isOpen
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 12

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Text {
                            textFormat: Text.PlainText
                            text: root.stepGlyph(root.stepEnter.state)
                            color: step3Card.isNow ? look.brass : look.good
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.Bold
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: "Step 3 · Enter the room"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(19)
                            font.weight: Font.Bold
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: step3Card.isNow
                            text: "now"
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            font.weight: Font.Bold
                        }

                        Link {
                            look: root.look
                            visible: step3Card.isInspecting
                            text: "Hide"
                            onPressed: root.toggleInspectStep("enter")
                        }
                    }

                    // Posted entry view when re-opening a done Step 3: hacker CRT "ACCESS GRANTED" moment
                    Rectangle {
                        visible: root.roomEntered && step3Card.isInspecting
                        Layout.fillWidth: true
                        implicitHeight: postedEntryCol.implicitHeight + 28
                        radius: 6
                        color: "#070c08"
                        border.width: 1
                        border.color: "#39e75f"
                        clip: true

                        Rectangle {
                            anchors.fill: parent
                            gradient: Gradient {
                                GradientStop { position: 0.0; color: "#184af626" }
                                GradientStop { position: 0.45; color: "#00000000" }
                                GradientStop { position: 1.0; color: "#14000000" }
                            }
                        }

                        Repeater {
                            model: Math.ceil(parent.height / 4)
                            delegate: Rectangle {
                                x: 0
                                y: index * 4
                                width: parent.width
                                height: 1
                                color: "#18000000"
                            }
                        }

                        ColumnLayout {
                            id: postedEntryCol
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                            spacing: 8

                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 10

                                Text {
                                    textFormat: Text.PlainText
                                    text: "> " + root.postedEntryView.accessGranted
                                    color: "#4af626"
                                    font.family: look.mono
                                    font.pixelSize: look.px(13)
                                    font.weight: Font.Bold
                                    font.letterSpacing: 1.4
                                }

                                Rectangle {
                                    visible: root.postedEntryView.number > 0
                                    radius: 3
                                    color: root.postedEntryView.number <= root.roomFirstLine ? "#123819" : "#2b200a"
                                    border.width: 1
                                    border.color: root.postedEntryView.number <= root.roomFirstLine ? "#39e75f" : "#ffb84d"
                                    implicitWidth: lineTagText.implicitWidth + 12
                                    implicitHeight: lineTagText.implicitHeight + 4

                                    Text {
                                        id: lineTagText
                                        anchors.centerIn: parent
                                        textFormat: Text.PlainText
                                        text: root.postedEntryView.number <= root.roomFirstLine
                                            ? ("FIRST LINE · #1–#" + root.roomFirstLine)
                                            : ("PAST THE FIRST " + root.roomFirstLine)
                                        color: root.postedEntryView.number <= root.roomFirstLine ? "#4af626" : "#ffb84d"
                                        font.family: look.mono
                                        font.pixelSize: look.px(11)
                                        font.weight: Font.DemiBold
                                    }
                                }
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: root.postedEntryView.headline
                                color: "#d7ffdc"
                                font.family: look.mono
                                font.pixelSize: look.px(16)
                                font.weight: Font.DemiBold
                                wrapMode: Text.Wrap
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.postedEntryView.displayActor !== ""
                                Layout.fillWidth: true
                                text: root.postedEntryView.displayActor
                                color: "#4af626"
                                font.family: look.mono
                                font.pixelSize: look.px(14)
                                font.weight: Font.DemiBold
                                wrapMode: Text.Wrap
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.postedEntryView.message !== ""
                                Layout.fillWidth: true
                                text: "\"" + root.postedEntryView.message + "\""
                                color: "#9ef7a8"
                                font.family: look.mono
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.postedEntryView.blockId > 0 || root.postedEntryView.date !== ""
                                Layout.fillWidth: true
                                text: (root.postedEntryView.blockId > 0 ? ("block " + root.postedEntryView.blockId) : "")
                                    + (root.postedEntryView.blockId > 0 && root.postedEntryView.date !== "" ? "  ·  " : "")
                                    + root.postedEntryView.date
                                color: "#5da86a"
                                font.family: look.mono
                                font.pixelSize: look.px(12)
                                wrapMode: Text.Wrap
                            }
                        }
                    }

                    // Room full notice when cap (1,111) is reached and user hasn't entered
                    Rectangle {
                        visible: !root.roomEntered && root.roomFull
                        Layout.fillWidth: true
                        implicitHeight: fullCol.implicitHeight + 24
                        radius: 6
                        color: "#0b0905"
                        border.width: 1
                        border.color: "#ffb84d"
                        clip: true

                        ColumnLayout {
                            id: fullCol
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                            spacing: 6

                            Text {
                                textFormat: Text.PlainText
                                text: "> ROOM FULL"
                                color: "#ffb84d"
                                font.family: look.mono
                                font.pixelSize: look.px(13)
                                font.weight: Font.Bold
                                font.letterSpacing: 1.2
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: "All " + Ui.formatCount(root.roomCap) + " room spots are taken. Entry #" + Ui.formatCount(root.roomCap + 1) + " is closed."
                                color: "#ffe3b0"
                                font.family: look.mono
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.roomEntered && !root.roomFull
                        Layout.fillWidth: true
                        text: root.pioneerBeforeLine
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    Field {
                        visible: !root.roomEntered && !root.roomFull
                        look: root.look
                        Layout.fillWidth: true
                        hint: "Optional note for the room (0 to 140 bytes)"
                        text: root.roomMessage
                        onTextChanged: if (text !== root.roomMessage) root.roomMessage = text
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.roomEntered && !root.roomFull
                        text: root.messageCheck.bytes + " / 140 bytes (optional)" + (root.messageCheck.error !== "" ? (" · " + root.messageCheck.error) : "")
                        color: !root.messageCheck.ok ? look.alarm : look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(13)
                    }

                    // Active Step 3 checklist (live progress while entering)
                    Rectangle {
                        visible: !root.roomEntered && !root.roomFull
                        Layout.fillWidth: true
                        implicitHeight: enterPartsCol.implicitHeight + 24
                        radius: 6
                        color: look.raised
                        border.width: 1
                        border.color: look.line

                        ColumnLayout {
                            id: enterPartsCol
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                            spacing: 10

                            Repeater {
                                model: root.enterPartsList
                                delegate: ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 3

                                    readonly property bool partRun: modelData.state === "running"
                                    readonly property bool partDone: modelData.state === "done"
                                    readonly property bool partFail: modelData.state === "failed"

                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: 8

                                        Text {
                                            textFormat: Text.PlainText
                                            text: root.partGlyph(modelData.state)
                                            color: partFail ? look.alarm : (partDone ? look.good : (partRun ? look.brass : look.dim))
                                            font.family: look.sans
                                            font.pixelSize: look.px(14)
                                            font.weight: Font.Bold
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            Layout.fillWidth: true
                                            text: root.partLetter(index) + " " + modelData.title
                                            color: partFail ? look.alarm : (partRun ? look.ink : (partDone ? look.ink : look.dim))
                                            font.family: look.sans
                                            font.pixelSize: look.px(14)
                                            font.weight: partRun ? Font.Bold : Font.Normal
                                            wrapMode: Text.Wrap
                                        }
                                    }

                                    Text {
                                        textFormat: Text.PlainText
                                        visible: modelData.line !== ""
                                        Layout.fillWidth: true
                                        Layout.leftMargin: 22
                                        text: modelData.line
                                        color: partFail ? look.alarm : (partDone ? look.good : (partRun ? look.brass : look.dim))
                                        font.family: look.sans
                                        font.pixelSize: look.px(13)
                                        font.weight: partRun || partFail ? Font.DemiBold : Font.Normal
                                        wrapMode: Text.Wrap
                                    }
                                }
                            }
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.roomEntered && !root.roomFull
                        Layout.fillWidth: true
                        text: root.enterSummary.keepOpenNote
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        font.weight: Font.DemiBold
                        wrapMode: Text.Wrap
                    }

                    // Inline transparency summary for entering the room (press = approval for built-in wallet)
                    Rectangle {
                        visible: !root.roomEntered && !root.roomFull
                        Layout.fillWidth: true
                        implicitHeight: enterTransCol.implicitHeight + 20
                        radius: 6
                        color: look.slate
                        border.width: 1
                        border.color: look.line

                        ColumnLayout {
                            id: enterTransCol
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
                            spacing: 6

                            Text {
                                textFormat: Text.PlainText
                                text: "What becomes public"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                font.weight: Font.DemiBold
                            }

                            Repeater {
                                model: root.enterSummary.whatBecomesPublic
                                delegate: Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: "• " + modelData
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(13)
                                    wrapMode: Text.Wrap
                                }
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.topMargin: 4
                                text: "What stays private"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                font.weight: Font.DemiBold
                            }

                            Repeater {
                                model: root.enterSummary.whatStaysPrivate
                                delegate: Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: "• " + modelData
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(13)
                                    wrapMode: Text.Wrap
                                }
                            }
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.roomEntered && !root.roomFull && root.enterPrereq !== ""
                        Layout.fillWidth: true
                        text: root.enterPrereq
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    RowLayout {
                        visible: !root.roomEntered && !root.roomFull
                        spacing: 10

                        Action {
                            look: root.look
                            strong: true
                            label: root.enterIsProblem ? "Try again" : "Prove and enter"
                            busyLabel: "Proving and entering…"
                            working: root.enterBusy
                            changes: true
                            busy: root.anyBusy
                            enabledNow: root.roomOpen && root.deployed && root.holdsNft && !root.roomEntered && !root.roomFull && root.canAffordEnterNow && root.messageCheck.ok && (root.usingNamesWallet || root.proverReady)
                            onPressed: root.startEnterRoom()
                        }

                        Action {
                            look: root.look
                            visible: root.enterOfferBuiltin && root.usingNamesWallet
                            label: "Use built-in wallet"
                            onPressed: root.selectWalletModule(Ui.CORE_MODULE)
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.roomEntered && root.enterLine !== "" && (!root.roomOpen || root.usingNamesWallet)
                        Layout.fillWidth: true
                        text: root.enterLine
                        color: root.enterIsProblem ? look.alarm : look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }
                }
            }

            // ── Step 4: Share on X (copy only, the sandbox opens no links) ───
            Rectangle {
                id: step4Card
                // Optional: open (not "now") once nothing required is left; copying the post marks it done.
                readonly property bool isDone: root.stepShare.state === "done"
                readonly property bool isOpen: (root.holdsNft || root.roomEntered) && (isDone || root.stepShare.state === "optional")
                readonly property bool isLater: root.stepShare.state === "later"
                Layout.fillWidth: true
                implicitHeight: isOpen ? (shareCol.implicitHeight + 32) : (step4CollapsedRow.implicitHeight + 24)
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line
                opacity: isLater ? 0.72 : 1.0

                RowLayout {
                    id: step4CollapsedRow
                    visible: !step4Card.isOpen
                    anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 16; rightMargin: 16 }
                    spacing: 10

                    Text {
                        textFormat: Text.PlainText
                        text: root.stepGlyph(root.stepShare.state)
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(16)
                    }

                    Text {
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        text: "Step 4 · " + root.stepShare.title + " · " + root.stepShare.line
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }
                }

                ColumnLayout {
                    id: shareCol
                    visible: step4Card.isOpen
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 12

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Text {
                            textFormat: Text.PlainText
                            text: root.stepGlyph(root.stepShare.state)
                            color: step4Card.isDone ? look.good : look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.Bold
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: "Step 4 · " + root.stepShare.title
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(19)
                            font.weight: Font.Bold
                        }

                        Text {
                            textFormat: Text.PlainText
                            text: step4Card.isDone ? "done" : "optional"
                            color: step4Card.isDone ? look.good : look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            font.weight: Font.Bold
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        text: "Copy this post and paste it into X."
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: shareBody.implicitHeight + 24
                        radius: 6
                        color: look.raised
                        border.width: 1
                        border.color: look.line

                        TextEdit {
                            id: shareBody
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                            textFormat: TextEdit.PlainText
                            readOnly: true
                            selectByMouse: true
                            text: root.shareText
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            wrapMode: TextEdit.Wrap
                        }
                    }

                    RowLayout {
                        spacing: 10

                        Action {
                            look: root.look
                            strong: true
                            label: (root.copyFeedback !== "" && root.copyFeedbackFor === "share") ? "Copied" : "Copy post"
                            enabledNow: root.shareText !== ""
                            onPressed: root.copyPost("share")
                        }

                        Text {
                            textFormat: Text.PlainText
                            readonly property bool justCopied: root.copyFeedback !== "" && root.copyFeedbackFor === "share"
                            visible: justCopied || step4Card.isDone
                            text: justCopied ? "Copied. Paste it into a new post on X." : "Post copied. Copy it again any time."
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                        }
                    }
                }
            }

            // ── Your wallet (reference card below the steps so balances never push the open step) ──
            Rectangle {
                id: walletCard
                Layout.fillWidth: true
                implicitHeight: walletCol.implicitHeight + 32
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                ColumnLayout {
                    id: walletCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 10

                    Text {
                        textFormat: Text.PlainText
                        text: "Your wallet"
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(18)
                        font.weight: Font.DemiBold
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: Ui.walletAddressLine({
                                account: root.activePublicAccount,
                                namesWallet: root.usingNamesWallet,
                                answered: root.coreAnswered,
                                helperInstalled: root.coreHelperInstalled,
                                error: root.coreWalletError
                            })
                            color: root.activePublicAccount !== "" ? look.ink : look.dim
                            font.family: look.mono
                            font.pixelSize: look.px(13)
                            wrapMode: Text.WrapAnywhere
                        }

                        Action {
                            look: root.look
                            label: (root.copyFeedback !== "" && root.copyFeedbackFor === "account") ? root.copyFeedback : "Copy"
                            enabledNow: root.activePublicAccount !== ""
                            onPressed: root.copyToClipboard(root.activePublicAccount)
                        }
                    }

                    // Built-in wallet: syncing (with elapsed time), or why the numbers may be old.
                    Text {
                        textFormat: Text.PlainText
                        readonly property string line: root.txWatchLine !== "" ? root.txWatchLine
                            : (root.usingNamesWallet ? "" : Ui.walletSyncLine(root.coreSync))
                        visible: line !== ""
                        Layout.fillWidth: true
                        text: line
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(13)
                        wrapMode: Text.Wrap
                    }

                    FactRow {
                        look: root.look
                        key: "Public balance"
                        value: root.balancesKnown ? Ui.formatLez(root.publicBalance) : "…"
                    }

                    FactRow {
                        look: root.look
                        key: "Private balance"
                        value: root.balancesKnown ? Ui.formatLez(root.privateBalance) : "…"
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.balanceLine !== ""
                        Layout.fillWidth: true
                        text: root.balanceLine
                        color: (root.publicBalance === "0" && root.privateBalance === "0") ? look.dim : look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !(root.holdsNft && root.roomEntered)
                        Layout.fillWidth: true
                        text: Ui.COST_SUMMARY_LINE
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(13)
                        wrapMode: Text.Wrap
                    }

                    Action {
                        look: root.look
                        visible: root.usingNamesWallet && !root.walletConnected
                        label: "Connect Names Wallet"
                        onPressed: root.connectWalletForAction("Read your public address and balances for Logos Pioneers", function() {})
                    }
                }
            }

            // 6. The room (dark CRT terminal log, monospace phosphor green on near-black)
            Rectangle {
                id: secretRoomCard
                Layout.fillWidth: true
                implicitHeight: roomCol.implicitHeight + 36
                radius: 8
                color: "#070c08"
                border.width: 1
                border.color: root.roomFull ? "#8c6320" : "#1f5c2b"
                clip: true

                // Subtle CRT phosphor top glow (plain QtQuick Gradient, zero shader modules)
                Rectangle {
                    anchors.fill: parent
                    gradient: Gradient {
                        GradientStop { position: 0.0; color: root.roomFull ? "#14ffb84d" : "#144af626" }
                        GradientStop { position: 0.22; color: "#00000000" }
                        GradientStop { position: 1.0; color: "#1c000000" }
                    }
                }

                // Subtle CRT horizontal scanlines (plain Rectangles, Qt 6.11 only)
                Repeater {
                    model: Math.ceil(secretRoomCard.height / 4)
                    delegate: Rectangle {
                        x: 0
                        y: index * 4
                        width: secretRoomCard.width
                        height: 1
                        color: "#18000000"
                    }
                }

                ColumnLayout {
                    id: roomCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 18 }
                    spacing: 12

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10

                        Text {
                            textFormat: Text.PlainText
                            text: "> THE ROOM"
                            color: "#4af626"
                            font.family: look.mono
                            font.pixelSize: look.px(18)
                            font.weight: Font.Bold
                            font.letterSpacing: 1.2
                        }

                        Rectangle {
                            radius: 3
                            color: root.roomFull ? "#291d08" : "#0e2413"
                            border.width: 1
                            border.color: root.roomFull ? "#ffb84d" : "#2a6e37"
                            implicitWidth: roomCapBadge.implicitWidth + 14
                            implicitHeight: roomCapBadge.implicitHeight + 6

                            Text {
                                id: roomCapBadge
                                anchors.centerIn: parent
                                textFormat: Text.PlainText
                                text: (root.roomFull ? "FULL · " : "") + ((root.roomLoaded || root.roomCountKnown) ? Ui.formatCount(root.roomTotal) : "…") + " / " + Ui.formatCount(root.roomCap)
                                color: root.roomFull ? "#ffb84d" : "#9ef7a8"
                                font.family: look.mono
                                font.pixelSize: look.px(12)
                                font.weight: Font.DemiBold
                            }
                        }

                        Item { Layout.fillWidth: true }

                        Rectangle {
                            id: roomRefreshBtn
                            radius: 4
                            color: refreshMouse.containsMouse ? "#16381d" : "#0c1c10"
                            border.width: 1
                            border.color: "#2a6e37"
                            implicitWidth: refreshLabel.implicitWidth + 18
                            implicitHeight: refreshLabel.implicitHeight + 10

                            Text {
                                id: refreshLabel
                                anchors.centerIn: parent
                                textFormat: Text.PlainText
                                text: root.roomLoading ? "[ SYNCING… ]" : "[ REFRESH ]"
                                color: "#4af626"
                                font.family: look.mono
                                font.pixelSize: look.px(12)
                                font.weight: Font.DemiBold
                            }

                            MouseArea {
                                id: refreshMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                enabled: !root.roomLoading
                                onClicked: root.refreshRoomList()
                            }
                        }
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        height: 1
                        color: "#1a4222"
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.roomError !== ""
                        Layout.fillWidth: true
                        text: "! ERROR: " + root.roomError
                        color: "#ffb84d"
                        font.family: look.mono
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.roomError === "" && root.roomEntries.length === 0
                        Layout.fillWidth: true
                        text: Ui.roomEmptyLine({ deployed: root.deployed, deployedKnown: root.deployedKnown, loaded: root.roomLoaded })
                        color: "#5da86a"
                        font.family: look.mono
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    Repeater {
                        model: root.roomEntries
                        delegate: ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            readonly property bool isOwnRow: Ui.stripAccountPrefix(modelData.account) === Ui.stripAccountPrefix(root.activePublicAccount)
                            readonly property string actorDisplay: Ui.formatEntryActor(modelData.account, root.lnsNames, modelData.number)
                            readonly property bool hasNote: String(modelData.message || "") !== ""

                            Rectangle {
                                Layout.fillWidth: true
                                implicitHeight: logText.implicitHeight + 14
                                radius: 4
                                color: isOwnRow ? "#102816" : "#0b140d"
                                border.width: 1
                                border.color: isOwnRow ? "#39e75f" : "#15361c"

                                Text {
                                    id: logText
                                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 7 }
                                    textFormat: Text.PlainText
                                    text: Ui.formatRoomLogLine(modelData, root.lnsNames)
                                    color: isOwnRow ? "#d7ffdc" : (hasNote ? "#a8f7b0" : "#7cd988")
                                    font.family: look.mono
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }
                            }

                            // Visible divider after #111 ("— the first 111 —")
                            RowLayout {
                                visible: Number(modelData.number) === root.roomFirstLine
                                Layout.fillWidth: true
                                Layout.topMargin: 4
                                Layout.bottomMargin: 4
                                spacing: 10

                                Rectangle {
                                    Layout.fillWidth: true
                                    height: 1
                                    color: "#ffb84d"
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    text: Ui.FIRST_LINE_DIVIDER
                                    color: "#ffb84d"
                                    font.family: look.mono
                                    font.pixelSize: look.px(13)
                                    font.weight: Font.Bold
                                    font.letterSpacing: 1.0
                                }

                                Rectangle {
                                    Layout.fillWidth: true
                                    height: 1
                                    color: "#ffb84d"
                                }
                            }
                        }
                    }
                }
            }

            // 7. Technical details (collapsed)
            TechDetails {
                look: root.look
                title: "Technical details"
                summary: root.networkLabel + " · " + Ui.walletBadgeLine(root.activeWalletModule)

                FactRow { look: root.look; key: "Network"; value: root.networkLabel }
                FactRow { look: root.look; key: "Wallet in use"; value: Ui.walletBadgeLine(root.activeWalletModule) }
                FactRow { look: root.look; key: "Mint program"; value: root.mintProgram || "(not deployed yet)"; monospace: true }
                FactRow { look: root.look; key: "Room program"; value: root.roomProgram || "(not deployed yet)"; monospace: true }
                FactRow { look: root.look; key: "Gate program"; value: root.gateProgram || "(not set)"; monospace: true }
                FactRow { look: root.look; key: "NFT program"; value: root.nftProgram || "(not set)"; monospace: true }
                FactRow { look: root.look; key: "Collection"; value: root.collectionId || "(not deployed yet)"; monospace: true }
                FactRow { look: root.look; key: "Art CID"; value: root.artCidLoaded || root.artCid || "(none)"; monospace: true }
                FactRow { look: root.look; visible: root.artManifestHash !== ""; key: "Art manifest tx"; value: root.artManifestHash; monospace: true }
                FactRow { look: root.look; visible: root.artError !== ""; key: "Art load detail"; value: root.artError; monospace: true }
                FactRow { look: root.look; key: "Public account"; value: root.activePublicAccount || "(none)"; monospace: true }
                FactRow { look: root.look; key: "Private account"; value: root.activePrivateAccount || "(none)"; monospace: true }
                FactRow { look: root.look; key: "Wallet folder"; value: root.walletDir || "(created on first open)"; monospace: true }

                Text {
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                    text: "Back up this folder to keep your Pioneer."
                    color: look.dim
                    font.family: look.sans
                    font.pixelSize: look.px(13)
                    wrapMode: Text.Wrap
                }

                // Faucet URL override
                Text {
                    textFormat: Text.PlainText
                    text: "Faucet address"
                    color: look.ink
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    font.weight: Font.DemiBold
                }

                Field {
                    look: root.look
                    Layout.fillWidth: true
                    code: true
                    hint: "https://lez.itsremi.app/faucet/pioneers"
                    text: root.faucetSettingDraft
                    onTextChanged: root.faucetSettingDraft = text
                }

                RowLayout {
                    spacing: 10
                    Action {
                        look: root.look
                        label: "Use this address"
                        onPressed: root.saveCustomFaucetUrl()
                    }
                    Action {
                        look: root.look
                        label: "Use the default"
                        onPressed: root.resetDefaultFaucetUrl()
                    }
                }

                Text {
                    textFormat: Text.PlainText
                    visible: root.faucetSettingLine !== ""
                    Layout.fillWidth: true
                    text: root.faucetSettingLine
                    color: look.dim
                    font.family: look.sans
                    font.pixelSize: look.px(13)
                    wrapMode: Text.Wrap
                }

                // Show recovery words (never served over module API)
                Action {
                    look: root.look
                    label: root.showRecoveryNote ? "Hide recovery words info" : "Show recovery words"
                    onPressed: root.showRecoveryNote = !root.showRecoveryNote
                }

                Text {
                    textFormat: Text.PlainText
                    visible: root.showRecoveryNote
                    Layout.fillWidth: true
                    text: "Recovery words and wallet keys are never returned over the module API so other apps cannot read them. Back up this folder to keep your Pioneer: " + (root.walletDir || "~/.config/logos-pioneers/wallet")
                    color: look.dim
                    font.family: look.sans
                    font.pixelSize: look.px(13)
                    wrapMode: Text.Wrap
                }
            }
        }
    }
}
