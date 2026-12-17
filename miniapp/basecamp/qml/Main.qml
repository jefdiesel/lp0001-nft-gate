// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (LP-0001): Basecamp QML view.
// Talks to its wallet ONLY through the Names Wallet SDK 1.1 (`NamesWalletSDK.mjs`, unchanged):
// checks for Names Wallet (`names`) first and falls back to the built-in wallet
// (`logos_pioneers_core`) using the same SDK path. All chain reads and faucet requests go
// through `logos_pioneers_core` (Basecamp's QML sandbox denies direct network access).
// Supports plain `qml` preview via `stubMode` ("empty", "funded", "claimed", "entered",
// "names_wallet", "not_deployed", "prover_missing", "room_full", "first_line_done",
// "username_free", "username_taken", "username_lns_held", "entered_with_username").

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

    // Set `stubMode` (e.g. "empty", "funded", "claimed", "entered", "names_wallet",
    // "not_deployed", "prover_missing", "room_full", "first_line_done",
    // "username_free", "username_taken", "username_lns_held", "entered_with_username") to render screen states in plain `qml`.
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
    property string myEntryUsername: ""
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
    property string faucetBalanceBefore: "0"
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
    property string pendingProofUsername: ""
    property var pendingEnterCallRequest: null

    // ── Claim & Enter live status ────────────────────────────────────────────
    property bool claimBusy: false
    property var activeClaimReq: null
    property string claimLine: ""
    property bool claimIsProblem: false
    property bool claimOfferBuiltin: false

    property string roomUsername: ""
    property bool usernameUserEdited: false
    property string usernameCheckTarget: ""
    property var usernameCheckResult: null
    property bool usernameChecking: false
    property int usernameCheckSeq: 0
    property string myLnsName: ""
    property string roomMessage: ""
    property bool enterBusy: false
    property var activeProofReq: null
    property var activeEnterReq: null
    property string enterLine: ""
    property bool enterIsProblem: false
    property bool enterOfferBuiltin: false
    property bool installingProver: false
    property string installJobId: ""
    property string installLine: ""

    // ── Room entries list (newest-last by number) & LNS reverse cache ────────
    property bool roomLoading: false
    property var roomEntries: []
    property int roomTotal: 0
    property int roomCap: 1111
    property int roomFirstLine: 111
    property bool roomFull: false
    property string roomError: ""
    property var lnsNames: ({})
    property var lnsInFlight: ({})

    readonly property var messageCheck: Ui.validateRoomMessage(roomMessage)
    readonly property var usernameStatus: Ui.formatUsernameStatus(roomUsername, usernameChecking, usernameCheckTarget, usernameCheckResult, myLnsName)
    readonly property bool usernameBlocked: usernameStatus.blocked
    readonly property bool anyBusy: claimBusy || enterBusy || installingProver
    // 0.4.3: entering is off. The room is being redeployed with usernames (the owner, 2026-12-17); the next
    // update points at the new room and turns this on. Claiming works as before.
    readonly property bool roomOpen: false
    readonly property string roomSoonLine: "The room opens soon, with usernames. Claim your Pioneer now; you can enter after the next update."
    readonly property bool canAffordClaimNow: Ui.canAffordClaim(publicBalance, privateBalance, pendingPrivateBalance)
    readonly property bool canAffordEnterNow: Ui.canAffordEnter(publicBalance, privateBalance, pendingPrivateBalance)
    readonly property string balanceLine: (!roomOpen && holdsNft && !roomEntered)
        ? "You hold a Logos Pioneer. The room opens soon."
        : Ui.balanceSummaryLine(publicBalance, privateBalance, runCostNeeded, {
        holdsNft: holdsNft,
        entered: roomEntered,
        roomFull: roomFull,
        pendingPrivateBal: pendingPrivateBalance
    })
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
    readonly property var postedEntryView: Ui.formatPostedEntry(ownRoomEntry, myEntryNumber, myEntryMessage, myEntryDate, myEntryBlockId, myEntryUsername, lnsNames, activePublicAccount)
    readonly property string shareText: Ui.shareText({
        holdsNft: holdsNft,
        entered: roomEntered,
        number: postedEntryView.number,
        username: myEntryUsername,
        lnsName: lnsNames[Ui.stripAccountPrefix(activePublicAccount)] || ""
    })

    // Hidden TextEdit used only to copy plain text to the system clipboard cleanly.
    TextEdit {
        id: clipHelper
        visible: false
        readOnly: false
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

    Timer {
        id: faucetPollTimer
        interval: 15000
        repeat: true
        running: root.faucetState === "waiting"
        onTriggered: root.refreshBalancesAfterFaucet()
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
        id: usernameCheckTimer
        interval: 150
        repeat: false
        onTriggered: root.runUsernameCheck(root.usernameCheckTarget)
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
            myEntryUsername = String(found.username || "")
            myEntryDate = String(found.date || "")
            myEntryBlockId = Number(found.blockId || 0)
        } else if (usingNamesWallet) {
            roomEntered = false
            myEntryNumber = 0
            myEntryMessage = ""
            myEntryUsername = ""
            myEntryDate = ""
            myEntryBlockId = 0
        }
    }

    function setRoomUsernameField(val) {
        var next = String(val || "")
        roomUsername = next
        if (typeof usernameField !== "undefined" && usernameField && usernameField.text !== next) {
            usernameField.text = next
        }
    }

    function onUsernameFieldEdited(rawText) {
        usernameUserEdited = true
        var norm = Ui.normalizeUsernameInput(rawText)
        roomUsername = norm
        if (typeof usernameField !== "undefined" && usernameField && usernameField.text !== norm) {
            usernameField.text = norm
        }
        scheduleUsernameCheck(norm, false)
    }

    function scheduleUsernameCheck(rawName, immediate) {
        var v = Ui.validateUsername(rawName)
        usernameCheckSeq = usernameCheckSeq + 1
        usernameCheckTimer.stop()
        if (v.empty || !v.ok) {
            usernameChecking = false
            usernameCheckTarget = v.normalized
            usernameCheckResult = null
            return
        }
        usernameChecking = true
        usernameCheckTarget = v.normalized
        usernameCheckResult = null
        if (immediate) {
            runUsernameCheck(v.normalized)
        } else {
            usernameCheckTimer.restart()
        }
    }

    function runUsernameCheck(targetName) {
        var norm = Ui.normalizeUsernameInput(targetName)
        if (norm === "") {
            usernameChecking = false
            return
        }
        var seq = usernameCheckSeq
        callModule(Ui.CORE_MODULE, "username_check", [norm], function(raw) {
            if (seq !== usernameCheckSeq) return
            usernameChecking = false
            var rep = SDK.reply(raw)
            var data = (rep.ok && rep.value && typeof rep.value === "object") ? rep.value : parseJson(raw)
            if (data && typeof data === "object" && data.valid !== undefined) {
                usernameCheckResult = data
            } else {
                usernameCheckResult = {
                    name: norm,
                    valid: true,
                    error: "",
                    taken: false,
                    taken_by: null,
                    lns: { status: "error", error: "Could not check LNS right now." }
                }
            }
        }, 15000)
    }

    function refreshOwnLnsName() {
        var bare = Ui.stripAccountPrefix(activePublicAccount)
        if (bare === "") return
        lookupLnsReverse(bare, function(name) {
            var clean = typeof name === "string" ? name.trim() : ""
            recordLnsName(bare, clean)
            myLnsName = clean
            var isUsernameStub = stubMode === "username_free" || stubMode === "username_taken" || stubMode === "username_lns_held"
            if (clean !== "" && !roomEntered && !usernameUserEdited && roomUsername === "" && !isUsernameStub) {
                var v = Ui.validateUsername(clean)
                if (v.ok && !v.empty) {
                    setRoomUsernameField(v.normalized)
                    scheduleUsernameCheck(v.normalized, false)
                }
            }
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

        // 1. Always ensure the built-in wallet is created on first open and load core status.
        refreshCoreStatus(function() {
            loadCollectionArt()
            refreshRoomList()
            if (stubMode === "username_free") {
                usernameUserEdited = true
                setRoomUsernameField("novapioneer")
                scheduleUsernameCheck("novapioneer", true)
            } else if (stubMode === "username_taken") {
                usernameUserEdited = true
                setRoomUsernameField("alice")
                scheduleUsernameCheck("alice", true)
            } else if (stubMode === "username_lns_held") {
                usernameUserEdited = true
                setRoomUsernameField("satoshi")
                scheduleUsernameCheck("satoshi", true)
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
                walletDir = String(st.wallet_dir || "")
                if (st.network) {
                    networkLabel = String(st.network.label || networkLabel)
                    deployed = st.network.deployed === true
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
                if (st.balances && !usingNamesWallet) {
                    publicBalance = Ui.normalizeDigits(st.balances["public"])
                    privateBalance = Ui.normalizeDigits(st.balances["private"])
                    pendingPrivateBalance = Ui.normalizeDigits(st.balances.pending_private_native)
                    if (st.balances.full_run_needed) runCostNeeded = Ui.normalizeDigits(st.balances.full_run_needed)
                }
                if (st.holding && !usingNamesWallet) {
                    holdsNft = st.holding.holds_nft === true
                }
                if (st.room && typeof st.room === "object") {
                    roomTotal = Number(st.room.total !== undefined ? st.room.total : roomTotal)
                    if (st.room.cap) roomCap = Number(st.room.cap)
                    if (st.room.first_line) roomFirstLine = Number(st.room.first_line)
                    roomFull = st.room.full === true || (roomCap > 0 && roomTotal >= roomCap)
                    if (!usingNamesWallet) {
                        roomEntered = st.room.entered === true
                        myEntryNumber = Number(st.room.entry_number || 0)
                        if (st.room.entry_message !== undefined) myEntryMessage = String(st.room.entry_message || "")
                        if (st.room.entry_username !== undefined) myEntryUsername = String(st.room.entry_username || "")
                        if (st.room.entry_block_time_ms) myEntryDate = Ui.formatUtcDate(st.room.entry_block_time_ms)
                        if (st.room.entry_block_id) myEntryBlockId = Number(st.room.entry_block_id)
                    }
                }
                faucetUrl = String(st.faucet_url || "")
                faucetDefaultUrl = String(st.faucet_default_url || "")
                faucetCustom = st.faucet_custom === true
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
                if (!row) continue
                if (row.account_kind === "public") publicBalance = Ui.normalizeDigits(row.balance)
                if (row.account_kind === "private") {
                    privateBalance = Ui.normalizeDigits(row.balance)
                    pendingPrivateBalance = Ui.normalizeDigits(row.pending_native || "0")
                }
            }
            if (faucetState === "waiting" && Ui.compareDecimalStrings(publicBalance, faucetBalanceBefore) > 0) {
                faucetState = "arrived"
                faucetLine = Ui.faucetStatusLine(faucetUrl, "arrived", null)
            }
        }, function() {
            if (!usingNamesWallet) refreshCoreStatus(null)
        })
    }

    function refreshBalancesAfterFaucet() {
        if (usingNamesWallet) {
            refreshActiveWalletBalances()
        } else {
            refreshCoreStatus(function() {
                if (faucetState === "waiting" && Ui.compareDecimalStrings(publicBalance, faucetBalanceBefore) > 0) {
                    faucetState = "arrived"
                    faucetLine = Ui.faucetStatusLine(faucetUrl, "arrived", null)
                }
            })
        }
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
                if (res.cap) roomCap = res.cap
                if (res.firstLine) roomFirstLine = res.firstLine
                roomFull = res.full === true || (roomCap > 0 && roomTotal >= roomCap)
                roomError = ""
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
        faucetBalanceBefore = publicBalance
        var payload = JSON.stringify({ url: faucetUrl, account: target })
        callModule(Ui.CORE_MODULE, "faucet", [payload], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true) {
                faucetRequestedOnce = true
                markFaucetClaimed(target, res.amount)
                faucetState = "waiting"
                faucetLine = Ui.faucetStatusLine(faucetUrl, "waiting", res)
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
        connectWalletForAction("Claim a free Logos Pioneers NFT into your private account", function() {
            if (!activePrivateAccount) {
                claimIsProblem = true
                claimLine = "No private account was shared by this wallet."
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
                    claimLine = Ui.claimStatusLine(req, usingNamesWallet)
                    if (!usingNamesWallet && req && req.state === "pending") {
                        pendingClaimRequest = req
                    }
                },
                update: function(req) {
                    if (attempt !== claimAttempt) return
                    activeClaimReq = req
                    claimLine = Ui.claimStatusLine(req, usingNamesWallet)
                },
                done: function(req) {
                    if (attempt !== claimAttempt) return
                    activeClaimReq = req
                    pendingClaimRequest = null
                    claimBusy = false
                    claimLine = Ui.claimStatusLine(req, usingNamesWallet)
                    claimIsProblem = req.state !== "done"
                    if (req.state === "done") {
                        holdsNft = true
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
                    if (usingNamesWallet) claimOfferBuiltin = true
                }
            })
        })
    }

    function approveClaimSheet() {
        if (!pendingClaimRequest) return
        var id = pendingClaimRequest.request
        pendingClaimRequest = null
        claimLine = "Moving LEZ to your private account…"
        callModule(Ui.CORE_MODULE, "approve_request", [id, ""], function(raw) {
            var res = SDK.reply(raw)
            if (!res.ok) {
                claimBusy = false
                claimIsProblem = true
                claimLine = res.error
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
        if (usernameBlocked) {
            enterIsProblem = true
            enterLine = usernameStatus.text || "Pick a different username."
            return
        }
        if (!messageCheck.ok) {
            enterIsProblem = true
            enterLine = messageCheck.error
            return
        }
        var chosenUsername = Ui.normalizeUsernameInput(roomUsername)
        connectWalletForAction("Enter the Logos Pioneers room with your public account", function() {
            enterBusy = true
            enterLine = "Preparing membership proof…"
            var reqObj = Ui.buildMembershipProofRequest(currentConfigObject(), activePublicAccount, roomMessage, chosenUsername)
            ensureSdk().call("request_membership_proof", [JSON.stringify(reqObj)], function(val) {
                activeProofReq = val
                enterLine = Ui.enterStatusLine(val, null, usingNamesWallet)
                if (!usingNamesWallet && val && val.request) {
                    pendingProofMessage = roomMessage
                    pendingProofUsername = chosenUsername
                    pendingProofRequest = val
                } else {
                    pendingProofUsername = chosenUsername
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
            enterLine = Ui.enterStatusLine(val, activeEnterReq, usingNamesWallet)
            var st = val && val.status ? String(val.status.state || "") : ""
            if (st === "ready" && val.status.proof && val.status.proof.slot) {
                var slotHex = String(val.status.proof.slot)
                activeProofReq = null
                submitRoomEnterCall(slotHex, pendingProofMessage || roomMessage, pendingProofUsername)
            } else if (st === "failed" || st === "rejected" || st === "cancelled" || st === "expired") {
                activeProofReq = null
                enterBusy = false
                enterIsProblem = st === "failed"
            }
        }, function(err) {
            enterLine = String((err && err.error) || "Waiting for proof status…")
        })
    }

    function submitRoomEnterCall(slotHex, message, username) {
        var callSpec
        try {
            callSpec = Ui.buildRoomEnterCall(currentConfigObject(), slotHex, message, username)
        } catch (eEnc) {
            enterBusy = false
            enterIsProblem = true
            enterLine = String(eEnc)
            return
        }
        enterLine = "Sending your room entry…"
        ensureSdk().proposeCall(callSpec.programId, callSpec.accountsJson, callSpec.instructionHex, callSpec.summary, {
            sent: function(req) {
                activeEnterReq = req
                enterLine = Ui.enterStatusLine(null, req, usingNamesWallet)
                // User already clicked "Prove and enter" on the separate approval sheet.
                if (!usingNamesWallet && req && req.state === "pending" && req.request) {
                    callModule(Ui.CORE_MODULE, "approve_request", [req.request, ""], function() {})
                }
            },
            update: function(req) {
                activeEnterReq = req
                enterLine = Ui.enterStatusLine(null, req, usingNamesWallet)
            },
            done: function(req) {
                activeEnterReq = req
                enterBusy = false
                enterLine = Ui.enterStatusLine(null, req, usingNamesWallet)
                enterIsProblem = req.state !== "done"
                if (req.state === "done") {
                    roomEntered = true
                    if (req.result && req.result.number) myEntryNumber = Number(req.result.number)
                    if (req.result && req.result.message !== undefined) myEntryMessage = String(req.result.message || "")
                    else myEntryMessage = pendingProofMessage !== "" ? pendingProofMessage : roomMessage
                    if (req.result && req.result.username !== undefined) myEntryUsername = String(req.result.username || "")
                    else myEntryUsername = pendingProofUsername || Ui.normalizeUsernameInput(roomUsername)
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

            // Collection art card (painted onto Canvas from verified RGBA pixels)
            Rectangle {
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

                    Canvas {
                        id: artCanvas
                        visible: root.artState === "ready" && root.artPixels !== null
                        Layout.alignment: Qt.AlignLeft
                        Layout.preferredWidth: 240
                        Layout.preferredHeight: 240
                        width: 240
                        height: 240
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
                        Layout.fillWidth: true
                        implicitHeight: Math.max(120, artFallbackCol.implicitHeight + 32)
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

                    Text {
                        textFormat: Text.PlainText
                        visible: root.artState === "ready" && root.artSourceLabel !== ""
                        text: "Art verified from LEZ · " + root.artSourceLabel
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(13)
                        wrapMode: Text.Wrap
                        Layout.fillWidth: true
                    }
                }
            }

            // Not deployed / prover-missing notices
            Rectangle {
                visible: !root.deployed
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

            // In-app account access approval sheet (for built-in wallet SDK request_access)
            Rectangle {
                visible: root.pendingAccessRequest !== null
                Layout.fillWidth: true
                implicitHeight: accSheetCol.implicitHeight + 28
                radius: 8
                color: look.card
                border.width: 2
                border.color: look.brass

                ColumnLayout {
                    id: accSheetCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                    spacing: 10

                    Text {
                        textFormat: Text.PlainText
                        text: "Approve wallet access"
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(18)
                        font.weight: Font.DemiBold
                    }

                    Text {
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        text: root.pendingAccessRequest ? root.pendingAccessRequest.reason : ""
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    RowLayout {
                        spacing: 10
                        Action {
                            look: root.look
                            strong: true
                            label: "Approve access"
                            onPressed: root.approvePendingAccess()
                        }
                        Action {
                            look: root.look
                            label: "Decline"
                            onPressed: root.rejectPendingAccess()
                        }
                    }
                }
            }

            // 2. Your wallet
            Rectangle {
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
                        font.pixelSize: look.px(20)
                        font.weight: Font.DemiBold
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 10

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: root.activePublicAccount !== "" ? root.activePublicAccount : "Creating wallet…"
                            color: look.ink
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

                    FactRow {
                        look: root.look
                        key: "Public balance"
                        value: Ui.formatLez(root.publicBalance)
                    }

                    FactRow {
                        look: root.look
                        key: "Private balance"
                        value: Ui.formatLez(root.privateBalance)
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

            // 3. Get test LEZ (faucet pre-filled with active wallet's public address)
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: faucetCol.implicitHeight + 32
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                ColumnLayout {
                    id: faucetCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 12

                    Text {
                        textFormat: Text.PlainText
                        text: "Get test LEZ"
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(20)
                        font.weight: Font.DemiBold
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.faucetClaimedNow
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
                        look: root.look
                        Layout.fillWidth: true
                        code: true
                        hint: "Public initial key or account address"
                        text: root.faucetFieldAddress
                        onTextChanged: if (text !== root.faucetFieldAddress) root.faucetFieldAddress = text
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.faucetClaimedNow
                        Layout.fillWidth: true
                        text: Ui.faucetClaimedLine(root.faucetClaimedAmount)
                        color: look.good
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    RowLayout {
                        spacing: 12
                        visible: !root.faucetClaimedNow || root.faucetState === "waiting"

                        Action {
                            look: root.look
                            visible: !root.faucetClaimedNow
                            strong: !root.holdsNft && root.publicBalance === "0" && root.privateBalance === "0"
                            label: "Claim test LEZ"
                            busyLabel: "Asking the faucet…"
                            working: root.faucetState === "asking"
                            enabledNow: root.faucetUrl !== "" && root.faucetFieldAddress.trim() !== "" && !root.faucetClaimedNow
                            onPressed: root.requestTestLez()
                        }

                        Action {
                            look: root.look
                            label: "Refresh balance"
                            onPressed: root.refreshBalancesAfterFaucet()
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.faucetLine !== "" && (!root.faucetClaimedNow || root.faucetState === "waiting")
                        Layout.fillWidth: true
                        text: root.faucetLine
                        color: root.faucetState === "error" ? look.alarm : (root.faucetState === "arrived" ? look.good : look.ink)
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }
                }
            }

            // 4. Claim your Pioneer
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: claimCol.implicitHeight + 32
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                ColumnLayout {
                    id: claimCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 12

                    Text {
                        textFormat: Text.PlainText
                        text: "Claim your Pioneer"
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(20)
                        font.weight: Font.DemiBold
                    }

                    Text {
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        text: root.holdsNft
                            ? "You hold a Logos Pioneers NFT, in your private account."
                            : ("Free mint (network fees only). " + Ui.PROVING_NOTE)
                        color: root.holdsNft ? look.good : look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    // Separate in-app claim approval sheet (for built-in wallet)
                    Rectangle {
                        visible: root.pendingClaimRequest !== null
                        Layout.fillWidth: true
                        implicitHeight: claimSheetCol.implicitHeight + 24
                        radius: 6
                        color: look.raised
                        border.width: 2
                        border.color: look.brass

                        ColumnLayout {
                            id: claimSheetCol
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                            spacing: 8

                            Text {
                                textFormat: Text.PlainText
                                text: "Approve private claim"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(16)
                                font.weight: Font.DemiBold
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: "Moves needed test LEZ to your private account (if needed) and claims one Logos Pioneers NFT privately. Your private account ID is not published."
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }

                            RowLayout {
                                spacing: 10
                                Action {
                                    look: root.look
                                    strong: true
                                    label: "Approve claim"
                                    onPressed: root.approveClaimSheet()
                                }
                                Action {
                                    look: root.look
                                    label: "Decline"
                                    onPressed: root.rejectClaimSheet()
                                }
                            }
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.claimPrereq !== ""
                        Layout.fillWidth: true
                        text: root.claimPrereq
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    RowLayout {
                        spacing: 10

                        Action {
                            look: root.look
                            strong: root.deployed && !root.holdsNft && root.canAffordClaimNow && (root.usingNamesWallet || root.proverReady)
                            label: "Claim your Pioneer"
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
                        visible: root.claimLine !== ""
                        Layout.fillWidth: true
                        text: root.claimLine
                        color: root.claimIsProblem ? look.alarm : (root.holdsNft ? look.good : look.ink)
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }
                }
            }

            // 5. Enter the room (with SEPARATE proof approval sheet)
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: enterCol.implicitHeight + 32
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                ColumnLayout {
                    id: enterCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 12

                    Text {
                        textFormat: Text.PlainText
                        text: "Enter the room"
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(20)
                        font.weight: Font.DemiBold
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.roomOpen && !root.roomEntered
                        Layout.fillWidth: true
                        text: root.roomSoonLine
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    // Posted entry view after entering: hacker CRT "ACCESS GRANTED" moment
                    Rectangle {
                        visible: root.roomEntered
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
                                text: root.postedEntryView.username !== ""
                                    ? ("Username: " + root.postedEntryView.username)
                                    : root.postedEntryView.displayActor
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
                        text: "Enter the Logos Pioneers room with an optional username and optional note (up to 140 bytes). " + Ui.PROVING_NOTE
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.roomEntered && !root.roomFull
                        text: "Username (optional)"
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        font.weight: Font.DemiBold
                    }

                    Field {
                        id: usernameField
                        visible: !root.roomEntered && !root.roomFull
                        look: root.look
                        Layout.fillWidth: true
                        hint: "Username (optional)"
                        text: root.roomUsername
                        onTextChanged: if (text !== root.roomUsername) root.onUsernameFieldEdited(text)
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: !root.roomEntered && !root.roomFull && root.usernameStatus.text !== ""
                        Layout.fillWidth: true
                        text: root.usernameStatus.text
                        color: root.usernameStatus.tone === "alarm" ? look.alarm : (root.usernameStatus.tone === "good" ? look.good : look.dim)
                        font.family: look.sans
                        font.pixelSize: look.px(13)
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

                    // SEPARATE membership proof approval sheet (never bundled with claim)
                    Rectangle {
                        visible: !root.roomEntered && !root.roomFull && root.pendingProofRequest !== null
                        Layout.fillWidth: true
                        implicitHeight: proofSheetCol.implicitHeight + 24
                        radius: 6
                        color: look.raised
                        border.width: 2
                        border.color: look.brass

                        ColumnLayout {
                            id: proofSheetCol
                            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                            spacing: 8

                            Text {
                                textFormat: Text.PlainText
                                text: "Approve membership proof"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(17)
                                font.weight: Font.DemiBold
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: "What becomes public: your room account (" + root.activePublicAccount + "), "
                                    + (root.pendingProofUsername !== "" ? ("Username: " + root.pendingProofUsername + ", ") : "")
                                    + (root.pendingProofMessage !== "" ? ("your note (\"" + root.pendingProofMessage + "\")") : "no note")
                                    + ", and a fresh proof slot."
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: "What is not shown: which Logos Pioneers NFT you hold or which private account holds it."
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: Ui.PROVING_NOTE
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                wrapMode: Text.Wrap
                            }

                            RowLayout {
                                spacing: 10
                                Action {
                                    look: root.look
                                    strong: true
                                    label: "Prove and enter"
                                    onPressed: root.approveProofAndEnterSheet()
                                }
                                Action {
                                    look: root.look
                                    label: "Decline"
                                    onPressed: root.declineProofSheet()
                                }
                            }
                        }
                    }

                    RowLayout {
                        visible: !root.roomEntered && !root.roomFull
                        spacing: 10

                        Action {
                            look: root.look
                            strong: root.roomOpen && root.deployed && root.holdsNft && !root.roomEntered && !root.roomFull && root.canAffordEnterNow && !root.usernameBlocked && (root.usingNamesWallet || root.proverReady)
                            label: "Enter the room"
                            busyLabel: "Proving and entering…"
                            working: root.enterBusy
                            changes: true
                            busy: root.anyBusy
                            enabledNow: root.roomOpen && root.deployed && root.holdsNft && !root.roomEntered && !root.roomFull && root.canAffordEnterNow && root.messageCheck.ok && !root.usernameBlocked && (root.usingNamesWallet || root.proverReady)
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
                        visible: !root.roomEntered && root.enterLine !== ""
                        Layout.fillWidth: true
                        text: root.enterLine
                        color: root.enterIsProblem ? look.alarm : (root.roomEntered ? look.good : look.ink)
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }
                }
            }

            // 5b. Share on X (the owner, 2026-12-17): copy only, the sandbox opens no links.
            Rectangle {
                visible: root.holdsNft
                Layout.fillWidth: true
                implicitHeight: shareCol.implicitHeight + 32
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                ColumnLayout {
                    id: shareCol
                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 16 }
                    spacing: 12

                    Text {
                        textFormat: Text.PlainText
                        text: "Share on X"
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(20)
                        font.weight: Font.DemiBold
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
                            onPressed: root.copyToClipboard(root.shareText, "share")
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.copyFeedback !== "" && root.copyFeedbackFor === "share"
                            text: "Copied. Paste it into a new post on X."
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                        }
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
                                text: (root.roomFull ? "FULL · " : "") + Ui.formatCount(root.roomTotal) + " / " + Ui.formatCount(root.roomCap)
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
                        visible: !root.roomLoading && root.roomError === "" && root.roomEntries.length === 0
                        Layout.fillWidth: true
                        text: root.deployed ? "> NO ENTRIES YET. BE #0001." : "> STANDING BY — ROOM LOG APPEARS ONCE DEPLOYED."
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
                            readonly property string actorDisplay: Ui.formatEntryActor(modelData.account, root.lnsNames, modelData.username)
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
