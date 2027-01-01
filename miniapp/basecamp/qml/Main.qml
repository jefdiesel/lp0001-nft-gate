// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers (LP-0001): Basecamp QML view.
// Talks to its wallet ONLY through the Names Wallet SDK 1.1 (`NamesWalletSDK.mjs`, unchanged):
// checks for Names Wallet (`names`) first and falls back to the built-in wallet
// (`logos_pioneers_core`) using the same SDK path. All chain reads and faucet requests go
// through `logos_pioneers_core` (Basecamp's QML sandbox denies direct network access).
// Supports plain `qml` preview via `stubMode` ("empty", "funded", "claimed", "entered",
// "entered_pioneer_name", "names_wallet", "not_deployed", "prover_missing", "room_full",
// "first_line_done", "claim_running_shield", "claim_running_prove", "claim_done",
// "room_closed_share", "syncing", "tools-outdated").

import QtQuick
import QtQuick.Layouts
import Logos.Theme
import "NamesWalletSDK.mjs" as SDK
import "networks.mjs" as Networks
import "verify.mjs" as Verify
import "pioneers_ui.mjs" as Ui
import "collections_ui.mjs" as ColUi
import "mint_ui.mjs" as MintUi
import "send_ui.mjs" as SendUi
import "share_ui.mjs" as ShareUi
import "finisher_ui.mjs" as FinUi
import "portraits_ui.mjs" as PortUi
import "picture_anim.mjs" as PicAnim
import "StubModule.mjs" as Stub
import "kit"

Item {
    id: root
    objectName: "logosPioneers.root"
    property Look look: Look {}
    // From the window's edge to the page: less in a narrow window (a 390 px Basecamp window leaves
    // the app 290), as on the claim page.
    readonly property int pageEdge: width < 560 ? 16 : look.edge

    // Set `stubMode` (e.g. "empty", "funded", "claimed", "entered", "entered_pioneer_name",
    // "names_wallet", "not_deployed", "prover_missing", "room_full", "first_line_done",
    // "claim_running_shield", "claim_running_prove", "claim_done", "room_closed_share", "syncing", "tools-outdated") to render screen states in plain `qml`.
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
    property bool networkFailed: false
    // An NFT claimed for another app that was sent and isn't in a block yet (0.10.6), until it is.
    property var sentMint: null
    // The NFTs sent to other wallets (0.11.0; core 0.9.0), and whether the core can send.
    property var sentCopies: []
    property bool coreCanSend: false
    property int sentCopiesShown: 3
    // The collection whose copy was sent before: claiming it again takes a second yes.
    property string colClaimAskConfig: ""
    property var coreSync: ({ known: false, fresh: false, running: false, seconds: 0, busy: false, error: "" })
    property bool coreHelperInstalled: false
    property string coreWalletError: ""
    property var coreView: null
    // After a transaction: {kind, before, startedMs} until its result shows (see watchTx).
    property var txWatch: null
    // "Refresh balance" was pressed: the button says "Checking…" until a sync that started after the press is in.
    property double balanceCheckAskedMs: 0
    // How often the wallet is polled (0: not at all). A failed sync is tried again, but slowly.
    readonly property int walletPollMs: usingNamesWallet ? (txWatch !== null ? 15000 : 0)
        : (txWatch !== null || coreSync.running || balanceCheckAskedMs > 0) ? 3000
        : (coreSync.error !== "" ? 20000 : 0)
    // When the poll timer last asked the core for its status (ms; 0: answered).
    property double walletPollSentMs: 0
    property string txWatchLine: ""
    property bool proverReady: false
    property bool helperOutdated: false
    property bool proverInstallConfigured: false
    property string proverMessage: ""
    property string walletDir: ""
    property string builtinPublicAccount: ""
    property string builtinPublicInitialKey: ""
    property string builtinPrivateAccount: ""
    property bool holdsNft: false
    property bool roomEntered: false
    /// A room entry sent before this opening, not seen to land yet (0.7.2).
    property bool entryOnItsWay: false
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
    // "Another account" was pressed: the box is the person's, no refresh fills it again (0.10.8).
    property bool faucetOther: false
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

    // ── Proof requests from other apps (0.9, LP-0001 T4) ─────────────────────
    // The request on the sheet (an item of Ui.readProofRequests), and how many wait behind it.
    property var sheetReq: null
    property int sheetMore: 0
    // "" (no sheet), ask, approving, declining, progress, done, failed, declined, or gone.
    property string sheetPhase: ""
    property string sheetLine: ""
    property string sheetLineTone: ""
    property string sheetDetail: ""
    property string sheetFailCode: ""
    property string sheetGoneLine: ""
    property string sheetBackLine: ""
    // Back or Close was pressed on an answered sheet: the next request may take its place.
    property bool sheetLeft: false
    // Requests answered here (approved or declined): never shown again.
    property var sheetAnswered: ({})
    // When a read was sent and not answered yet (ms; 0: none): one at a time.
    property double sheetPollSentMs: 0
    property double sheetProgressSentMs: 0
    // The core can't say how another app's proof goes (no owner read of it yet).
    property bool sheetProgressUnknown: false
    property double sheetNowMs: 0
    // The sheet is asking (Approve or Not now still to press): the page is held at its top.
    readonly property bool sheetAsking: sheetPhase === "ask" || sheetPhase === "approving" || sheetPhase === "declining"
    readonly property var proofSheet: Ui.proofSheetModel(sheetReq, {
        collection: collectionId,
        program: nftProgram,
        publicBalance: publicBalance,
        privateBalance: privateBalance,
        pendingPrivate: pendingPrivateBalance,
        balancesKnown: !usingNamesWallet && coreSync.known,
        proverReady: proverReady,
        holdsNftKnown: !usingNamesWallet && coreSync.known,
        holdsNft: holdsNft,
        // Its words point at Get a top-up only when the button can show.
        topupReady: Ui.proofSheetCallable("topup", stubMode !== ""),
        nowMs: sheetNowMs
    })
    // Get a top-up (the faucet's /faucet/pioneers/topup, asked through the core's topup).
    property bool topupBusy: false
    property string topupLine: ""
    property string topupTone: ""
    // The route's amount and limits (Ui.readTopupInfo), read once the button is offered; null
    // until then (the words use the faucet's defaults).
    property var topupInfo: null
    property bool topupInfoAsked: false
    // A sent top-up on its way: the public balance when it was sent, and its amount (0.9). The
    // green line turns into "Arrived" once the balance goes up.
    property bool topupWaiting: false
    property string topupBeforePublic: "0"
    property string topupAmount: ""
    // When this wallet may ask for its next top-up (ms; 0: now or unknown).
    property double topupNextMs: 0
    readonly property string topupNextLine: Ui.topupNextLine(topupNextMs, sheetNowMs > 0 ? Math.max(sheetNowMs, Date.now()) : Date.now())
    onPublicBalanceChanged: noteTopupArrival()
    readonly property bool topupOfferedNow: Ui.proofSheetCallable("topup", stubMode !== "")
        && Ui.topupOffered({ namesWallet: usingNamesWallet, faucetClaimed: ownFaucetClaimed, holdsNft: holdsNft })
    onTopupOfferedNowChanged: if (topupOfferedNow) loadTopupInfo(false)

    // ── In-app approval sheets (for built-in wallet SDK requests) ────────────
    property var pendingAccessRequest: null
    property var pendingClaimRequest: null
    // Each Claim press gets a number; replies from an older attempt are ignored (an expired earlier
    // request once reset a running claim to "problem", 2026-12-17).
    property int claimAttempt: 0
    property int enterAttempt: 0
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
    // 0.7.1: one proof status call at a time (0 = none in flight), and the proof request whose
    // room entry was already sent, so a late or doubled reply never sends a second entry.
    property double proofPollInFlightSinceMs: 0
    property string proofEntrySentFor: ""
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
    // Entries the last room read could not load.
    property int roomUnread: 0
    property var lnsNames: ({})
    property var lnsInFlight: ({})

    // ── Top tab & Collections tab state ──────────────────────────────────────
    property string activeTab: ColUi.TAB_PIONEER
    property bool collectionsLoading: false
    // What to call after the next load (null: nothing), one per refresh asked for during this one.
    property var collectionsWaiting: []
    property bool collectionsLoaded: false
    property string collectionsError: ""
    // Some listed collections could not be read; the ones already shown stay.
    property string collectionsNotice: ""
    // The held copies were read at least once (until then no Claim button shows).
    property bool heldCopiesKnown: false
    property var collectionsRaw: []
    property var heldCopies: []
    // A held copy's "Printed in block N" is on its way (0.9.0: the core looks for it in the
    // background once a game claim lands): its copies are listed again, quietly, from the list
    // that last showed one waiting (ms; 0: not now), for at most ColUi.BLOCK_POLL_FOR_MS.
    property double blockPollSinceMs: 0
    property bool heldCopiesReading: false
    property var pendingCreate: null
    property var cidArtCache: ({})
    // Look-ups on their way: true, and false again when answered. Never `delete` a key of a plain object
    // that lives on: Qt 6.9.2 crashes after enough of them (0.10.9, tests/tst_long_use.qml).
    property var cidArtInFlight: ({})
    // Animated pictures (0.8.2). Each atlas a picture box shows comes from Basecamp's
    // SandboxImages, counted per box and freed when no box on or near the screen holds it.
    property var picAtlasReg: PicAnim.createRegistry()
    // How many animated pictures move right now (on screen, with the tab and the window shown).
    property int picAnimPlaying: 0
    // Bumped (at most every 150 ms) when the page scrolls or changes size: picture boxes check
    // again whether they are on screen.
    property int picViewTick: 0
    // The window shows (Basecamp hides it while another app is open; or it is minimised).
    readonly property bool picWindowShown: typeof Window === "undefined" || (Window.visibility !== 0 && Window.visibility !== 3)

    property bool colClaimBusy: false
    property string colClaimConfig: ""
    property string colClaimName: ""
    property string colClaimJobId: ""
    property string colClaimLine: ""
    property string colClaimError: ""
    property bool colClaimRefused: false
    property var colClaimLastItem: null
    // Collections whose claim was sent and isn't seen on chain yet (collections_state
    // sent_claims, 0.8.0): a new Claim of one only follows that claim, which sends nothing, so
    // without the proving tools its Claim follows it instead of waiting.
    property var colSentClaims: []
    property string colSettledJobId: ""
    // When a collection step was sent but the chain hasn't shown it yet (job state not_seen_yet):
    // the app keeps checking, slower, instead of offering a retry that could pay or send twice.
    property double colClaimNotSeenSinceMs: 0
    property double addNotSeenSinceMs: 0
    readonly property int notSeenGiveUpMs: 15 * 60 * 1000
    property string addCidFromName: ""
    // Big view of a collection picture (512 px, loaded when its thumbnail is clicked).
    property string colBigUri: ""
    property string colBigKey: ""
    property var cidBigCache: ({})
    property var cidBigInFlight: ({})
    property string cidBigError: ""

    property bool addFormOpen: false
    property string addName: ""
    property string addCopies: "10"
    property string addPictureMode: "file"
    property string addPicturePath: ""
    property var addPictureInfo: null
    property var addPicturePreview: null
    property string addPictureError: ""
    property string addCidInput: ""
    property bool addCidChecking: false
    property bool addCidVerified: false
    property var addCidPreview: null
    property string addCidError: ""
    // Raised by every edit and every new check or choice: a reply to an older one is ignored.
    property int addCidRun: 0
    property int addPictureRun: 0
    property bool addBusy: false
    // Discard of an unfinished collection: the first press arms it, the second discards.
    property bool discardArmed: false
    property bool discardBusy: false
    onPendingCreateChanged: if (pendingCreate === null) discardArmed = false
    property string addJobId: ""
    property string addLine: ""
    property string addError: ""
    // The last add was started at the bottom of the form (else at the top of the card): its
    // progress and result show there, beside the button that was pressed.
    property bool addAtForm: false
    readonly property bool addShownAtForm: addAtForm && (addFormOpen || addBusy)
    // The claim's progress and result show in that collection's row, beside its Claim button
    // (above the list only when it isn't listed).
    readonly property bool colClaimInList: mergedCollections.some(function(c) { return c.config === colClaimConfig })
    // Collections and the proving tools (0.8.0): adding a collection (its pictures, its picture
    // list and the collection itself) and claiming a copy are public sends, which the Pioneers
    // helper simulates with RISC Zero's prover before they go out. While the core's own check says
    // the tools aren't ready (status prover.ready), those buttons stay off and their card offers to
    // install them; they turn on by themselves once ready. Names Wallet changes nothing: Collections
    // always run on the Pioneers helper and wallet. Never before a status was read (the core checks
    // again when a step starts).
    readonly property bool colProverWaiting: coreAnswered && !proverReady
    // Add collection, or Resume of an unfinished collection that isn't on chain yet (one that is has
    // only its listing left, which sends nothing).
    readonly property bool addProverWaiting: colProverWaiting && ColUi.createNeedsProver(pendingCreate)
    // Where the line and Install button show: beside Add collection on the form (an unfinished
    // collection shows them in its own box, beside Resume), and once above the list's Claim buttons.
    readonly property bool addFormProverShown: addProverWaiting && pendingCreate === null && !addBusy
    // With the form closed, beside the Try again above it.
    readonly property bool addErrorProverShown: addFormProverShown && !addFormOpen && addError !== ""
    // A Claim of a collection whose claim was already sent is on: it follows that claim.
    readonly property bool claimProverShown: colProverWaiting && roomEntered && ColUi.anyClaimWaits(mergedCollections, heldCopiesKnown, colProverWaiting, colSentClaims)
    // The Try again above the list waits too; it says why there when the list doesn't.
    readonly property bool colClaimRetryWaits: ColUi.claimWaitsForProver(colClaimLastItem, colProverWaiting, colSentClaims)
    readonly property bool claimBannerProverShown: colClaimRetryWaits && colClaimRefused && colClaimError !== "" && !colClaimInList && colClaimLastItem !== null && !claimProverShown
    property string addDoneLine: ""
    // One picture per copy (mint v2): offered when collections_list says so (per_copy.available).
    property var perCopyOffer: null
    readonly property bool perCopyAvailable: perCopyOffer !== null && perCopyOffer.available === true
    property var addPictures: []
    property var addPicturesPreview: null
    property bool addPicturesChecking: false
    property string addPicturesProgress: ""
    property string addPicturesError: ""
    property int addPicturesRun: 0
    readonly property var addPicturesStored: {
        var out = []
        for (var i = 0; i < addPictures.length; i++) out.push(Number(addPictures[i].stored || 0))
        return out
    }
    readonly property var addPerCopyCostInfo: ColUi.perCopyCostLine(ColUi.perCopyCost(perCopyOffer, addPicturesStored), pioneersBalance)
    readonly property bool addHasPerCopyCost: addPictureMode === "files" && addPictures.length > 0 && !addPicturesChecking
    readonly property bool addBalanceShort: addHasPerCopyCost && perCopyAvailable && addPerCopyCostInfo.short
    readonly property string addCostLine: addHasPerCopyCost ? addPerCopyCostInfo.line
        : (addPictureMode === "files" ? ColUi.COST_FAUCET_LINE
        : ColUi.singleCostLine(perCopyOffer, addPictureMode === "file" && addPictureInfo ? (addPictureInfo.stored_size || addPictureInfo.size) : 0, pioneersBalance))

    readonly property var mergedCollections: ColUi.mergeCollectionsList(collectionsRaw, heldCopies, activePublicAccount).items

    // ── Item and collection views (0.8.1) ──
    // The item view shows one held copy (by holding); the collection view one listed collection
    // (by config). While one shows, the rest of the tab (but an open Finisher sheet) is hidden. A
    // copy opened from a collection view goes back to it ("collection"), else to Your copies.
    property string copyViewHolding: ""
    property string copyViewFrom: ""
    property string colViewConfig: ""
    // The Completion grid's order ("score", "time" or "number") and how many cards show.
    property string colViewSort: "score"
    property int colViewPage: ColUi.COPIES_PAGE
    // The referee's list of printed copies for the collection view (ColUi.printedCopiesFrom, with
    // its `config`), and the config whose list is being read.
    property var colViewList: null
    property string colViewListLoadingFor: ""
    // The item view's big picture (BIG_SIDE: a note picture comes at its own 384 px).
    property string viewBigUri: ""
    property string viewBigError: ""
    // The view cards' pictures, read one at a time (the core answers one call at a time).
    property var viewThumbQueue: []
    property bool viewThumbBusy: false
    // Where the page was scrolled before a view opened (back goes there again).
    property real listReturnY: 0
    property real colViewReturnY: 0
    readonly property var copyViewItem: ColUi.findHeldCopy(heldCopies, copyViewHolding)
    readonly property var colViewItem: ColUi.findCollection(mergedCollections, colViewConfig)
    readonly property bool copyViewShown: copyViewItem !== null
    readonly property bool colViewShown: !copyViewShown && colViewItem !== null
    readonly property bool colListShown: !copyViewShown && !colViewShown
    readonly property var copyViewModel: ColUi.copyView(copyViewItem, copyViewItem !== null ? (cidArtCache[ColUi.heldCopyPicture(copyViewItem)] || null) : null)
    // The listed collection of the copy in the item view (its game, whether it has a picture each).
    readonly property var copyViewCollection: copyViewItem !== null ? ColUi.findCollection(mergedCollections, copyViewItem.config) : null
    // Its piece came out, or is another one now, while its page is open (0.12.2).
    readonly property string copyViewPicture: copyViewModel !== null ? copyViewModel.picture : ""
    onCopyViewPictureChanged: if (copyViewPicture !== "" && copyViewPicture !== viewBigUri) { viewBigUri = copyViewPicture; viewBigError = ""; ensureCidBig(viewBigUri) }
    // How many copies there are (0: not known here).
    readonly property int copyViewCopies: {
        var art = copyViewModel !== null ? cidArtCache[copyViewModel.picture] : null
        return art && art.piece ? Number(art.piece.of) || 0 : copyViewCollection !== null ? Number(copyViewCollection.copies) || 0 : 0
    }
    readonly property bool copyViewOwnPicture: copyViewItem !== null && Number(copyViewItem.copy_number || 0) > 0 && !copyViewModel.notePicture && !!cidArtCache[copyViewModel.picture] && cidArtCache[copyViewModel.picture].isList === true
    readonly property var colViewArt: colViewItem !== null ? (cidArtCache[colViewItem.uri] || null) : null
    readonly property string colViewKind: ColUi.collectionViewKind(colViewItem, colViewArt !== null && colViewArt.isList === true)
    readonly property var colViewHeld: colViewItem !== null ? ColUi.heldInCollection(heldCopies, colViewItem.config) : []
    // The referee's list, when it was read for the collection on screen.
    readonly property var colViewListHere: colViewList !== null && colViewItem !== null && colViewList.config === colViewItem.config ? colViewList : null
    readonly property bool colViewListOk: colViewListHere !== null && colViewListHere.state === "ok"
    readonly property int colViewTotal: colViewKind === "completion" ? (colViewListOk ? colViewListHere.copies.length : colViewHeld.length)
        : (colViewKind === "percopy" ? Math.min(ColUi.MAX_PER_COPY_PICTURES, Number(colViewArt.listCount || colViewItem.copies || 0)) : colViewHeld.length)
    readonly property var colViewCards: colViewKind === "completion" && colViewListOk ? ColUi.printedCopyCards(colViewListHere.copies, ColUi.shownSort(colViewSort, colViewListHere.copies), heldCopies, colViewPage, colViewItem.uri)
        : (colViewKind === "percopy" ? ColUi.perCopyCards(colViewItem, colViewTotal, heldCopies, colViewPage)
        : (colViewItem !== null ? ColUi.ownCopyCards(heldCopies, colViewItem.config) : []))
    // New cards (the list came, the picture said it is one per copy, a refresh): their pictures.
    onColViewCardsChanged: if (colViewShown) Qt.callLater(loadViewThumbs)

    // ── Finisher NFTs (0.7.2): the `lez.game.finish` intent from LNS Browser ──
    // {id, params, requester, received, quote, problem, done, answered}: one at a time.
    property var finIntent: null
    property bool finQuoting: false
    property bool finClaimBusy: false
    property string finJobId: ""
    // The game whose claim job runs (the sheet's, or a Try again from "Your Finisher claims").
    property string finJobGame: ""
    property string finLine: ""
    // "", "good", "pending" or "bad": the colour of finLine.
    property string finLineTone: ""
    property bool finFaucetBusy: false
    property string finFaucetLine: ""
    property var finClaims: []
    // Claims seen accepted moments ago, {game id: until ms} (0.9): a claims list asked before the
    // change keeps their rows (FinUi.mergeClaims).
    property var finClaimHeld: ({})
    // After the referee accepted: ask until the copy is in a block (or POLL_FOR_MS passed), for
    // every claim on its way at once (0.7.2): {game_id: until ms}, asked in turn.
    property var finWatchUntil: ({})
    property int finWatchTurn: 0
    // The game whose watch status call is out ("" when none).
    property string finWatchGame: ""
    readonly property int finWatchCount: Object.keys(finWatchUntil).length
    // Games already watched this session (a claim still on its way after a restart is watched once).
    property var finWatchedOnce: ({})
    // The game whose "Check now" runs.
    property string finCheckingGame: ""
    // A status call of the watch is out (the core answers one call at a time: never stack them).
    property bool finWatchAsking: false
    // The last answer handed to Basecamp (shown by the stub screens and read by the copy tests).
    property var finLastAnswer: null
    // The main account's balance read since the quote (after a payment), "" until then.
    property string finLiveBalance: ""
    // A balance read for the sheet is out (never stacked: the core answers one call at a time).
    property bool finBalanceAsking: false
    // Games whose watch was renewed once because the referee had lost their claim (0.7.2).
    property var finWatchRenewed: ({})
    // The claim job's last step (a new step reads the balance again).
    property string finJobStep: ""
    // The saved claims were read at least once (0.7.2): before that, a game with no saved claim
    // may still have been paid for, so a request is never answered "refused" for it.
    property bool finClaimsRead: false
    readonly property var finSheet: finIntent && finIntent.quote ? FinUi.sheetModel(finIntent.quote, finLiveBalance, finRandomPictureCompletions) : null
    // The network's Completion collections whose copies carry a "no" field (0.8.2, networks.mjs).
    property var finRandomPictureCompletions: []
    // The sheet waits for Claim short of LEZ: its balance is read again by itself (0.7.2).
    // A request with no price waits for its answer from the saved claims (0.7.2): the sheet says
    // Checking and has no Close, so leaving it can never answer before that.
    readonly property bool finAnswerWaiting: finIntent !== null && finIntent.answered !== true && !finIntent.quote && String(finIntent.problem || "") !== ""
    readonly property bool finShortWaiting: finIntent !== null && finSheet !== null && finSheet.needsMore === true && !finClaimBusy && finIntent.done !== true && String(finIntent.problem || "") === ""
    // A game NFT claim needs no proving tools (0.8.2): Claim on the sheet and Try again in the
    // claims card never wait for them. An older helper is refused by the core with its own words.
    // The claims "Your game NFT claims" lists: all but the landed ones (0.8.1), which are in Your
    // copies. Only what shows is hidden: finClaims keeps them all.
    readonly property var finClaimsShown: FinUi.shownClaims(finClaims)
    // ── Portraits tab (0.8.0): portraits drawn by the core from a seed ──
    // The seed field (a random seed at start) and the count field, as typed.
    property string portraitSeed: ""
    property string portraitCount: PortUi.DEFAULT_COUNT
    // The seed of the set shown, and the set: [{draw, key, traits, oneIn, pngBytes, pixels}].
    property string portraitSeedShown: ""
    property var portraits: []
    // The last draw the core looked at for this set (a replacement starts after it).
    property double portraitLastDraw: -1
    // The portrait shown large (-1: none).
    property int portraitBig: -1
    // What runs: "" | "generate" | "shuffle" | "replace" | "handoff" (one at a time).
    property string portraitBusy: ""
    property string portraitLine: ""
    property string portraitError: ""
    property string portraitHandoffLine: ""
    property string portraitHandoffError: ""
    // Raised by every press: a reply to an older one is ignored.
    property int portraitRun: 0
    // The folder the add form's pictures came from, their trait counts and the cover's pixels.
    property string portraitFormFolder: ""
    property string portraitFormNote: ""
    property var portraitFormCover: null
    readonly property var portraitSeedCheck: PortUi.validateSeed(portraitSeed)
    readonly property var portraitCountCheck: PortUi.validateCount(portraitCount)
    readonly property var portraitBigItem: portraitBig >= 0 && portraitBig < portraits.length ? portraits[portraitBig] : null
    readonly property bool portraitNoteShown: addPictureMode === "files" && PortUi.handoffNoteApplies(addPictures, portraitFormFolder)
    readonly property var addNameCheck: ColUi.validateCollectionName(addName)
    readonly property var addCopiesCheck: ColUi.validateCopies(addCopies)
    readonly property var addFormCheck: ColUi.validateAddForm(addFormOptions())

    readonly property var messageCheck: Ui.validateRoomMessage(roomMessage)
    readonly property bool anyBusy: claimBusy || enterBusy || installingProver || colClaimBusy || addBusy
    // Entering is off while the room is closed; the next update turns this on. Claiming works as before.
    readonly property bool roomOpen: true
    readonly property bool stubShowsRoomStep: stubMode === "claimed" || stubMode === "claim_done" || stubMode === "room_full"
    readonly property bool effectiveRoomOpen: roomOpen || stubShowsRoomStep
    readonly property string roomSoonLine: "The room opens soon. Claim your Pioneer now; you can enter after the next update."
    readonly property bool canAffordClaimNow: Ui.canAffordClaim(publicBalance, privateBalance, pendingPrivateBalance)
    readonly property bool canAffordEnterNow: Ui.canAffordEnter(publicBalance, privateBalance, pendingPrivateBalance)
    readonly property bool claimNeedsShieldNow: Ui.claimNeedsShield(privateBalance, pendingPrivateBalance)
    readonly property bool balancesKnown: usingNamesWallet || coreSync.known
    // What the built-in account, which pays for collections, holds ("" = not known yet).
    readonly property string pioneersBalance: !usingNamesWallet && coreSync.known ? publicBalance : ""
    readonly property string balanceLine: claimBusy
        ? "Claiming your Pioneer…"
        : !balancesKnown ? ""
        : ((!effectiveRoomOpen && holdsNft && !roomEntered)
        ? "You hold a Logos Pioneer. The room opens soon."
        : Ui.balanceSummaryLine(publicBalance, privateBalance, runCostNeeded, {
        holdsNft: holdsNft,
        entered: roomEntered,
        roomFull: roomFull,
        entryOnItsWay: entryOnItsWay,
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
        entryOnItsWay: entryOnItsWay && !enterBusy,
        publicBal: publicBalance,
        privateBal: privateBalance,
        pendingPrivateBal: pendingPrivateBalance,
        usingNamesWallet: usingNamesWallet,
        proverReady: proverReady
    })
    // This wallet's own claim, for the steps and the top-up; faucetClaimedNow is about the account in
    // the box, which can be someone else's (0.10.8).
    readonly property bool ownFaucetClaimed: usingNamesWallet ? faucetClaimedNow : coreFaucetClaimed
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
        pendingPrivate: pendingPrivateBalance,
        balancesKnown: balancesKnown,
        roomFull: roomFull,
        nextStep: stepsModel.steps.filter(function(st) { return st.id === stepsModel.current })[0] || null
    })
    readonly property string shareText: Ui.shareText({
        holdsNft: holdsNft,
        entered: roomEntered,
        number: postedEntryView.number,
        username: Ui.pioneerNameHeld(postedEntryView.number),
        lnsName: lnsNames[Ui.stripAccountPrefix(activePublicAccount)] || ""
    })
    readonly property var stepsModel: Ui.pioneerSteps({
        faucetClaimed: ownFaucetClaimed,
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
        id: picViewTimer
        interval: 150
        repeat: false
        onTriggered: root.picViewTick += 1
    }

    Timer {
        id: copyResetTimer
        interval: 2000
        repeat: false
        onTriggered: { root.copyFeedback = ""; root.copyFeedbackFor = "" }
    }

    // While the built-in wallet syncs, after a failed sync, or until a transaction's result shows, ask again.
    Timer {
        id: walletPollTimer
        interval: Math.max(1000, root.walletPollMs)
        repeat: true
        running: root.walletPollMs > 0
        onTriggered: root.pollWallet()
    }

    // Follows an entry sent before the app was closed until it lands (0.7.2).
    Timer {
        interval: 5000
        repeat: true
        running: root.entryOnItsWay && !root.roomEntered && !root.enterBusy
        onTriggered: root.refreshCoreStatus(null)
    }

    Timer {
        id: proofPollTimer
        interval: 2000
        repeat: true
        running: root.activeProofReq !== null && root.enterBusy && root.pendingProofRequest === null
        onTriggered: root.pollMembershipProof()
    }

    // Other apps' proof requests: read every 2 s while the app is open (0.9).
    Timer {
        id: proofSheetPollTimer
        interval: Ui.PROOF_SHEET_POLL_MS
        repeat: true
        running: true
        triggeredOnStart: true
        onTriggered: root.pollProofRequests()
    }

    // An approved request from another app: follow its proof until it ends.
    Timer {
        interval: Ui.PROOF_SHEET_PROGRESS_MS
        repeat: true
        running: root.sheetPhase === "progress" && !root.sheetProgressUnknown
        triggeredOnStart: true
        onTriggered: root.pollSheetProgress()
    }

    Timer {
        id: quietTimer
        property var onFire: null
        interval: 1000
        repeat: false
        onTriggered: if (onFire) onFire()
    }

    Timer {
        id: installPollTimer
        interval: 2000
        repeat: true
        running: root.installingProver && root.installJobId !== ""
        onTriggered: root.pollInstallJob()
    }

    Timer {
        id: colClaimPollTimer
        interval: root.colClaimNotSeenSinceMs > 0 ? 6000 : 1500
        repeat: true
        running: root.stubMode === "" && root.colClaimBusy && root.colClaimJobId !== ""
        onTriggered: root.pollCollectionClaimJob()
    }

    Timer {
        id: colCreatePollTimer
        interval: root.addNotSeenSinceMs > 0 ? 6000 : 1500
        repeat: true
        running: root.stubMode === "" && root.addBusy && root.addJobId !== ""
        onTriggered: root.pollCollectionCreateJob()
    }

    // An NFT that was sent: its copy is looked for while Collections is open.
    Timer {
        interval: 20000
        repeat: true
        running: root.stubMode === "" && root.sentMint !== null && root.colListShown && root.activeTab === ColUi.TAB_COLLECTIONS
        onTriggered: root.lookForSentMint()
    }

    // A copy on its way to another wallet: the chain is read again while Collections is open.
    Timer {
        interval: 20000
        repeat: true
        running: root.stubMode === "" && root.activeTab === ColUi.TAB_COLLECTIONS && SendUi.anySending(root.heldCopies)
        onTriggered: root.refreshHeldCopies()
    }

    // While a held copy waits for its print block: one quiet held-copies read a tick (0.9.0).
    Timer {
        id: blockPollTimer
        interval: ColUi.blockPollEvery(root.heldCopies)
        repeat: true
        running: root.stubMode === "" && root.blockPollSinceMs > 0
        onTriggered: root.pollHeldBlocks()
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
            var y = step3Card.mapToItem(mainCol, 0, 0).y + mainCol.y - root.pageEdge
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

    // ── Finisher NFTs: serving `lez.game.finish` ─────────────────────────────
    //
    // LNS Browser asks with {version, game_root, game_id, name, title, replay} (strings only).
    // Pioneers shows ONE sheet (the account and the cost), and on Claim the core stores the run
    // record, opens the NFT holding and asks the referee. The answer {ok, state, message,
    // replay_cid, number} goes back as soon as the referee accepted (or refused); Pioneers keeps
    // asking until the copy is in a block. Every handled answer is transport ok: LNS Browser
    // reads `data.ok` and `data.state`. Once anything was paid or sent the answer is ok: true
    // ("working" until the referee accepted), so LNS Browser never offers to pay again.
    Connections {
        target: root.stubMode === "" && typeof logos !== "undefined" && logos ? logos : null
        ignoreUnknownSignals: true
        function onIntentRequested(requestId, intent, params, requesterName) {
            if (intent === MintUi.INTENT) {
                // A plain copy: what Basecamp hands over may be a host object, not a JS one.
                var asked = null
                try { asked = JSON.parse(JSON.stringify(params)) } catch (e) { asked = null }
                mintSheet.open(requestId, asked, requesterName)
                return
            }
            if (intent !== FinUi.INTENT) return
            root.finisherIntentArrived(requestId, params, requesterName)
        }
    }

    Timer {
        id: finJobPollTimer
        interval: 2000
        repeat: true
        running: root.stubMode === "" && root.finClaimBusy && root.finJobId !== ""
        onTriggered: root.pollFinisherJob()
    }

    Timer {
        id: finWatchTimer
        interval: FinUi.POLL_MS
        repeat: true
        running: root.stubMode === "" && root.finWatchCount > 0
        onTriggered: root.watchFinisherCopy()
    }

    // Short of LEZ on the sheet: read what the account holds now and then, so test LEZ that
    // arrives turns Claim on without a press (0.7.2).
    Timer {
        id: finShortTimer
        interval: FinUi.SHORT_CHECK_MS
        repeat: true
        running: root.stubMode === "" && root.finShortWaiting
        onTriggered: root.checkFinisherShort()
    }

    // Basecamp gives up on an answer after 10 minutes: answer by 9.
    Timer {
        id: finAnswerByTimer
        interval: 5000
        repeat: true
        running: root.finIntent !== null && root.finIntent.answered !== true
        onTriggered: root.finisherAnswerDeadline()
    }

    // At the answer deadline: a claim that runs is "working" (ok: true, it may have paid); a
    // sheet nobody pressed Claim on started nothing.
    function finisherAnswerDeadline() {
        var it = finIntent
        if (!it || it.answered === true || Date.now() - it.received < FinUi.ANSWER_BY_MS) return
        // Only this request's own claim counts (a Try again of another game may run meanwhile).
        var ownClaim = finClaimBusy && finJobGame !== "" && finJobGame === String(it.params.game_id || "").toLowerCase()
        var waited = FinUi.SHEET_WAITED_LINE
        if (ownClaim) answerFinisher(true, FinUi.TIMED_OUT_LINE, "", FinUi.STATE_WORKING)
        else answerFinisherLeft(waited)
        // Answered "cancelled": the sheet ends and says why (one answer per request).
        if (finIntent && finIntent.answeredOk === false) finPatch({ line: waited, lineTone: "bad" })
    }

    // The core's answer for leaving this sheet when its claim was paid for in part already
    // (the quote's left_answer), else null.
    function finLeftAnswer() {
        if (!finIntent || !finIntent.quote) return null
        var a = finIntent.quote.left_answer
        return (a !== undefined && a !== null && typeof a === "object") ? a : null
    }

    // Cancel, Close or no press: "cancelled", or "working" when something was paid already, so
    // LNS Browser never pays twice (0.7.2).
    function answerFinisherLeft(line) {
        var paid = finLeftAnswer()
        if (paid !== null) answerFinisherWith(FinUi.fromCore(paid, { ok: true, message: FinUi.LEFT_PAID_LINE, state: FinUi.STATE_WORKING }))
        // No price shown (refused before its quote): the saved claims decide, as for its refusal.
        else if (finIntent && !finIntent.quote) answerFinisherWith(finisherSavedOr(finSheetGame(), line, FinUi.STATE_CANCELLED))
        else answerFinisher(false, line, "", FinUi.STATE_CANCELLED)
    }

    // What a request answers from the saved claims (0.7.2): the game's own answer (landed, or
    // working once anything was paid), else `line` with `state` (refused or cancelled) once the
    // claims were read. Never read (the core didn't answer): it may have been paid for, so
    // "working".
    function finisherSavedOr(gameId, line, state) {
        var saved = FinUi.savedAnswer(finClaims, gameId)
        if (saved !== null) return saved
        if (finClaimsRead) return FinUi.answer(false, line, "", state)
        return FinUi.answer(true, FinUi.UNSURE_LINE, "", FinUi.STATE_WORKING)
    }

    // The open sheet's game ("" when none), in lower case as the core names it.
    function finSheetGame() {
        return finIntent ? String(finIntent.params.game_id || "").toLowerCase() : ""
    }

    // The open sheet's own line (0.7.2): only its own game's claim writes it, so another game's
    // Try again never shows on it.
    function showSheetLine(game, line, tone) {
        var g = String(game || "").toLowerCase()
        if (g !== "" && finIntent && finSheetGame() === g) finPatch({ line: String(line || ""), lineTone: String(tone || "") })
    }

    // The running claim's line (its row in "Your Finisher claims") and the sheet's, for its game.
    function showFinLine(game, line, tone) {
        finLine = String(line || "")
        finLineTone = String(tone || "")
        showSheetLine(game, line, tone)
    }

    function finPatch(change) {
        if (!finIntent) return
        var next = {}
        var k = Object.keys(finIntent)
        for (var i = 0; i < k.length; i++) next[k[i]] = finIntent[k[i]]
        var c = Object.keys(change)
        for (var j = 0; j < c.length; j++) next[c[j]] = change[c[j]]
        finIntent = next
    }

    function respondIntent(requestId, data) {
        finLastAnswer = data
        console.log("logos_pioneers: " + FinUi.INTENT + " answered ok=" + data.ok + " state=" + data.state + ": " + data.message)
        answerIntent(requestId, data)
    }

    // The one way out for an answer to another app. Basecamp drops a whole answer that has a null in
    // it, and the app that asked would never hear how its request ended (0.12.1).
    function answerIntent(requestId, data) {
        if (stubMode !== "" || typeof logos === "undefined" || !logos || !logos.respond) return
        logos.respond(requestId, true, MintUi.sendable(data), "")
    }

    // MintRequestSheet's answer to the app that asked (0.10.0).
    function respondTo(requestId, data) {
        console.log("logos_pioneers: " + MintUi.INTENT + " answered ok=" + data.ok + " state=" + data.state + ": " + data.message)
        answerIntent(requestId, data)
    }

    // Takes the person back to the app that asked (0.10.2). Basecamp's answer is the same whether
    // or not the app came forward, so nothing waits for it.
    function bringForward(app) {
        var b = resolveBridge()
        if (b && b.request && app !== Ui.APP_NAME) b.request("basecamp.apps.launch", { app: app }, function() {})
    }

    // Hands a piece to Somewhere, which shows it to the person to post or not (PieceShare). Basecamp
    // doesn't tell an app what is installed: without a Somewhere that takes it, it says unavailable.
    function askSomewhere(params, answered) {
        var b = resolveBridge()
        if (b && b.request) b.request(ShareUi.SOMEWHERE, params, answered)
        else answered({ ok: false, error: "unavailable" })
    }

    // The faucet pays an account never used on chain by its initial key: `account`'s, if it is
    // the built-in wallet's ("" lets the core choose).
    function mintFaucetAccount(account) {
        var key = String(builtinPublicInitialKey || "").trim()
        if (key === "" || Ui.stripAccountPrefix(account) !== Ui.stripAccountPrefix(builtinPublicAccount)) return ""
        return Ui.defaultFaucetAccount(false, builtinPublicAccount, key, builtinPublicAccount)
    }

    // One payment from Names Wallet to an account of the built-in wallet, approved in Names (0.10.4).
    // It has an SDK of its own, so the wallet Logos Pioneers uses never changes.
    // tell(words, state): "open" while it waits, then "sent" or "failed".
    property var namesPayer: null
    property var namesPayment: null
    function payFromNames(account, amount, tell) {
        var ended = false
        var fail = function(words) { if (ended) return; ended = true; namesPayment = null; tell(MintUi.namesWords(words), "failed") }
        if (!namesPayer) {
            namesPayer = SDK.create({
                wallets: Ui.CANDIDATE_WALLETS.filter(function(w) { return w.name === Ui.NAMES_MODULE }),
                call: function(m, method, args, cb, ms) { return root.callModule(m, method, args, cb, ms) },
                later: function(fn, ms) { root.runLater(fn, ms) },
                open: function(app) { root.bringForward(app) },
                changed: function() {}
            })
        }
        var s = namesPayer
        // `connected`: the person shared an account a moment ago. Names Wallet then goes back to the
        // app that asked, on top of the payment that opened meanwhile, so it comes forward again (0.10.7).
        var pay = function(connected) {
            var step = function(r) { if (!ended) tell(SDK.requestLine(r, "the payment"), "open") }
            s.proposeTransfer("LEZ", String(amount), "Public/" + Ui.stripAccountPrefix(account), {
                sent: function(r, watcher) { if (ended) { watcher.withdraw(); return } namesPayment = watcher; step(r)
                    if (connected) root.runLater(function() {
                        if (!ended && namesPayment === watcher && watcher.request && watcher.request.state === "pending" && s.current) root.bringForward(s.current.app)
                    }, 1500)
                },
                update: step,
                done: function(r) {
                    if (ended) return
                    if (r.state !== "done") { fail(SDK.requestLine(r, "the payment")); return }
                    ended = true
                    namesPayment = null
                    tell("", "sent")
                },
                failed: function(r) { fail(r && r.error) }
            })
        }
        s.check({}, function(w) {
            if (w.state === "connected") { pay(false); return }
            if (w.state !== "disconnected") { fail(w.problem || w.error); return }
            s.connect("To send LEZ to your Logos Pioneers account, for the network fee of a claim.", {}, {
                waiting: function(r) { if (!ended) tell(SDK.requestLine(r, "the connection"), "open") },
                done: function(r) { if (ended) return; if (r && r.state === "approved") pay(true); else fail(SDK.requestLine(r, "the connection")) },
                failed: function(r) { fail(r && r.error) }
            })
        })
    }

    // The sheet closed: a payment nobody approved yet is withdrawn.
    function stopNamesPayment() {
        var w = namesPayment
        namesPayment = null
        if (w && w.request && w.request.state === "pending") w.withdraw()
    }

    // Answers the open request once; the sheet stays to show how it ended.
    function answerFinisher(ok, message, replayCid, state, number) {
        if (!finIntent || finIntent.answered === true) return
        answerFinisherWith(FinUi.answer(ok, message, replayCid, state, number))
    }

    // Answers the open request once with a ready answer (the core's, made plain by FinUi).
    // Basecamp takes one answer per request, so after an ok: false answer the sheet ends: a
    // later Claim or Try again on it could pay and land unheard (0.7.2).
    function answerFinisherWith(data) {
        if (!finIntent || finIntent.answered === true) return
        var patch = { answered: true, answeredOk: data.ok === true }
        if (data.ok !== true) patch.done = true
        finPatch(patch)
        respondIntent(finIntent.id, data)
    }

    // Scrolls the Collections tab so the sheet is in view (a request may arrive while the page
    // is scrolled down).
    function showFinisherSheet() {
        // The sheet shows in its place, over the list (0.8.1: never under an item or collection view).
        closeCollectionViews()
        Qt.callLater(function() {
            if (typeof finSheetCard === "undefined" || !finSheetCard || typeof flick === "undefined" || !flick) return
            var y = finSheetCard.mapToItem(mainCol, 0, 0).y + mainCol.y - root.pageEdge
            flick.contentY = Math.max(0, Math.min(y, flick.contentHeight - flick.height))
        })
    }

    // Short of LEZ on the sheet (every SHORT_CHECK_MS): what the account holds now, and once it
    // is enough, the sheet is checked again (a refresh: a failed one leaves it as it is).
    function checkFinisherShort() {
        if (!finShortWaiting || finBalanceAsking || finQuoting) return
        var askedFor = finIntent.id
        var account = String(finIntent.quote.account || "")
        var need = finSheet.total
        finBalanceAsking = true
        callModule(Ui.CORE_MODULE, "finisher", ["balance", "{}"], function(raw) {
            finBalanceAsking = false
            var res = parseJson(raw)
            if (!res || res.ok !== true || !finIntent || finIntent.id !== askedFor || !finShortWaiting) return
            if (String(res.account || "") !== account || !isFinite(Number(res.balance))) return
            finLiveBalance = String(res.balance)
            if (Number(res.balance) >= need) quoteFinisher(0, true)
        }, 20000)
    }

    // Reads what the main account holds now, for the sheet's "holds N LEZ" after a payment.
    function refreshFinisherBalance() {
        if (!finIntent || !finIntent.quote) return
        var account = String(finIntent.quote.account || "")
        callModule(Ui.CORE_MODULE, "finisher", ["balance", "{}"], function(raw) {
            var res = parseJson(raw)
            if (!res || res.ok !== true || !finIntent || !finIntent.quote) return
            if (String(res.account || "") !== account || String(finIntent.quote.account || "") !== account) return
            finLiveBalance = String(res.balance || "")
        }, 20000)
    }

    function finisherIntentArrived(requestId, params, requesterName) {
        // A plain copy: what Basecamp hands over may be a host object, not a JS one.
        var plain = null
        try { plain = JSON.parse(JSON.stringify(params)) } catch (e) { plain = null }
        var p = FinUi.plainParams(plain)
        var asked = String(p.game_id || "").trim().toLowerCase()
        // The claim for this game runs now (asked twice, or the same run again): nothing new.
        if (finClaimBusy && asked !== "" && asked === finJobGame) {
            respondIntent(requestId, FinUi.answer(true, FinUi.ALREADY_WORKING_LINE, "", FinUi.STATE_WORKING))
            showFinisherSheet()
            return
        }
        var sheetOpen = finIntent !== null && finIntent.answered !== true
        if (finClaimBusy || sheetOpen) {
            var same = sheetOpen && asked !== "" && asked === String(finIntent.params.game_id || "").toLowerCase()
            // Paid for in part already: "working" (the sheet goes on with it), never "refused".
            if (same && finLeftAnswer() !== null)
                respondIntent(requestId, FinUi.answer(true, FinUi.ALREADY_SHOWING_LINE, "", FinUi.STATE_WORKING))
            else
                answerFinisherBusy(requestId, asked, same ? FinUi.ALREADY_SHOWING_LINE : FinUi.BUSY_LINE)
            if (sheetOpen) {
                activeTab = ColUi.TAB_COLLECTIONS
                showFinisherSheet()
            }
            return
        }
        finFaucetLine = ""
        finLine = ""
        finLineTone = ""
        finLiveBalance = ""
        // `title`: the referee's name for the game, from the core's reply only (never the asking
        // app's words).
        finIntent = { id: requestId, params: p, requester: String(requesterName || ""), received: Date.now(),
            quote: null, problem: "", done: false, answered: false, title: "", line: "", lineTone: "" }
        // No list refresh first: the core answers one call at a time, and the sheet comes first.
        activeTab = ColUi.TAB_COLLECTIONS
        showFinisherSheet()
        var why = FinUi.checkParams(p)
        if (why !== "") {
            finPatch({ problem: why })
            answerFinisherUnlessPaid(why, asked)
            return
        }
        quoteFinisher()
    }

    // A request refused before its quote (its run can't be read): a game paid for in part, or
    // landed, still gets its own answer from the saved claims (0.7.2).
    function answerFinisherUnlessPaid(why, gameId) {
        var askedFor = finIntent.id
        callModule(Ui.CORE_MODULE, "finisher", ["claims", "{}"], function(raw) {
            var res = parseJson(raw)
            var read = res && res.ok === true && Array.isArray(res.claims)
            if (read) takeFinisherClaims(res.claims)
            // The page under the sheet: its list wasn't read yet when the request opened it (0.10.8).
            if (!collectionsLoaded && !collectionsLoading) refreshCollections(null)
            if (!finIntent || finIntent.id !== askedFor || finIntent.answered === true) return
            // The headline names the game when the saved claims know it (0.7.2).
            if (read && String(finIntent.title || "") === "") {
                var title = FinUi.knownTitle(res.claims, res.titles, gameId)
                if (title !== "") finPatch({ title: title })
            }
            answerFinisherNoPrice(finisherSavedOr(gameId, why, FinUi.STATE_REFUSED))
        }, 60000)
    }

    // Answers a request whose sheet shows no price (0.7.2). An ok: true answer is also the
    // sheet's line, so the sheet never says less than LNS Browser hears; accepted already
    // (landed, or on its way), the sheet ends with that state, as a quote that found it would.
    function answerFinisherNoPrice(data) {
        if (!finIntent || finIntent.answered === true) return
        if (data.ok === true) {
            var accepted = FinUi.acceptedState(data.state)
            finPatch({ line: String(data.message || ""), lineTone: data.state === "landed" ? "good" : "pending",
                done: accepted ? true : finIntent.done === true })
        }
        answerFinisherWith(data)
    }

    // Busy with another sheet or claim (0.7.2): a game already landed, or paid for in part, still
    // gets its own answer, read from the saved claims (no network); only a game with nothing paid
    // is told to wait. With no reply, the claims last read decide.
    function answerFinisherBusy(requestId, gameId, line) {
        callModule(Ui.CORE_MODULE, "finisher", ["claims", "{}"], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true && Array.isArray(res.claims)) takeFinisherClaims(res.claims)
            respondIntent(requestId, finisherSavedOr(gameId, line, FinUi.STATE_REFUSED))
        }, 60000)
    }

    // `refresh`: the sheet is shown already (after a failed claim, for Try again); a quote that
    // fails then leaves it as it is.
    function quoteFinisher(tries, refresh) {
        if (!finIntent || finQuoting) return
        var n = Number(tries) || 0
        var askedFor = finIntent.id
        finQuoting = true
        finFaucetLine = ""
        callModule(Ui.CORE_MODULE, "finisher", ["quote", JSON.stringify(finIntent.params)], function(raw) {
            finQuoting = false
            if (!collectionsLoaded && !collectionsLoading) refreshCollections(null)
            if (!finIntent) return
            if (finIntent.id !== askedFor) {
                // A newer request arrived while this quote was out (its own quote waited): ask for it.
                if (!finIntent.quote && finIntent.problem === "" && finIntent.answered !== true) quoteFinisher()
                return
            }
            var res = parseJson(raw)
            // The game's name as the referee lists it, for the headline of a sheet with no price.
            if (res && typeof res.title === "string" && res.title !== "") finPatch({ title: res.title })
            // Just opened: the helper or the wallet is still being set up. Ask again shortly.
            if (res && res.ok !== true && res.retry_soon === true && n < 6) {
                finQuoting = true
                runLater(function() { finQuoting = false; quoteFinisher(n + 1, refresh) }, 5000)
                return
            }
            if ((!res || res.ok !== true) && refresh === true && finIntent.quote) return
            if (!res || res.ok !== true) {
                var why = ColUi.noAnswer(res) ? FinUi.NO_CORE_LINE
                    : String((res && (res.message || res.error)) || FinUi.NO_CORE_LINE)
                finPatch({ problem: why, quote: null })
                // The core's own answer when it gave one. None (it timed out): the saved claims
                // decide, read again, so a game paid for in part is still "working" (0.7.2).
                if (res && res.answer) answerFinisherNoPrice(FinUi.fromCore(res.answer, { ok: false, message: why }))
                else answerFinisherUnlessPaid(why, finSheetGame())
                return
            }
            if (res.already === true) {
                var line = String(res.message || "")
                finPatch({ done: true, quote: null, line: line, lineTone: String(res.state || "") === "landed" ? "good" : "pending" })
                // Its row in the claims card says the same at once (0.8.2).
                if (FinUi.acceptedState(res.state)) {
                    finClaims = FinUi.upsertClaim(finClaims, finSheetGame(), { state: res.state,
                        number: res.number, message: line, replay_cid: res.replay_cid, answer: res.answer }, finClaimBase(finSheetGame()))
                    holdClaim(finSheetGame(), true)
                }
                answerFinisherWith(FinUi.fromCore(res.answer, { ok: true, message: line, replayCid: res.replay_cid,
                    state: res.state, number: res.number }))
                refreshFinisherClaims()
                return
            }
            finLiveBalance = ""
            var first = !finIntent.quote
            finPatch({ quote: res, problem: "" })
            if (first) showFinisherSheet()
        }, FinUi.QUOTE_TIMEOUT_MS)
    }

    function approveFinisher() {
        if (!finIntent || !finIntent.quote || finClaimBusy || finIntent.done === true) return
        // The NFT the sheet offered goes with it (0.8.1): the core starts only that one.
        startFinisherJob(FinUi.startArgs(finIntent.params, finIntent.quote), String(finIntent.params.game_id || "").toLowerCase(), true)
    }

    function cancelFinisher() {
        if (!finIntent || finClaimBusy) return
        answerFinisherLeft(FinUi.CANCELLED_LINE)
        finIntent = null
        finLine = ""
        finFaucetLine = ""
    }

    function closeFinisherSheet() {
        // Its answer is still being read from the saved claims: Close shows once it is answered.
        if (finClaimBusy || finAnswerWaiting) return
        if (finIntent && finIntent.answered !== true) answerFinisherLeft(FinUi.CANCELLED_LINE)
        finIntent = null
        finLine = ""
        finFaucetLine = ""
    }

    // Try again from "Your Finisher claims": the core reuses the stored run and the open holding.
    function retryFinisherClaim(gameId) {
        if (finClaimBusy || !gameId) return
        // A sheet for this game that has ended (answered, nothing more to claim on it) goes: its
        // "request has ended" would sit beside this claim's progress (0.7.2).
        if (finIntent && finIntent.done === true && finIntent.answered === true
            && String(finIntent.params.game_id || "").toLowerCase() === String(gameId).toLowerCase()) {
            finIntent = null
            finLine = ""
            finFaucetLine = ""
        }
        startFinisherJob({ game_id: String(gameId), resume: "true" }, String(gameId), false)
    }

    function startFinisherJob(args, gameId, fromSheet, secondTry) {
        finClaimBusy = true
        finJobId = ""
        finJobGame = gameId
        showFinLine(gameId, FinUi.STARTING_LINE, "pending")
        callModule(Ui.CORE_MODULE, "start", ["finisher_claim", JSON.stringify(args)], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true && res.already) {
                finClaimBusy = false
                // The core's saved claim: its row says what the sheet says at once (0.8.2).
                finClaims = FinUi.withClaim(finClaims, res.already)
                holdClaim(gameId, FinUi.acceptedState(res.already.state))
                var view = FinUi.claimRow(res.already)
                var line = String(res.already.message || view.line)
                showFinLine(gameId, line, view.onItsWay ? "pending" : "good")
                if (fromSheet) {
                    finPatch({ done: true })
                    answerFinisherWith(FinUi.fromCore(res.answer, { ok: true, message: line,
                        replayCid: res.already.replay_cid, state: res.already.state, number: res.already.number }))
                }
                refreshFinisherClaims()
                return
            }
            if (res && res.ok === true && res.job_id) {
                finJobId = String(res.job_id)
                finJobStep = ""
                if (stubMode !== "") pollFinisherJob()
                return
            }
            if (ColUi.noAnswer(res) && secondTry !== true) {
                // The start may have run: a second one finds that job (or starts it once).
                runLater(function() { startFinisherJob(args, gameId, fromSheet, true) }, 3000)
                return
            }
            finClaimBusy = false
            var why = ColUi.noAnswer(res) ? FinUi.NO_CORE_LINE : String((res && res.error) || FinUi.NO_CORE_LINE)
            showFinLine(gameId, why, "bad")
            // A start that never answered may still have run: then it is working, not refused.
            if (fromSheet) {
                answerFinisherWith(ColUi.noAnswer(res)
                    ? FinUi.answer(true, FinUi.TIMED_OUT_LINE, "", FinUi.STATE_WORKING)
                    : FinUi.fromCore(res && res.answer, { ok: false, message: why }))
            }
            refreshFinisherClaims()
        }, 20000)
    }

    function pollFinisherJob() {
        if (!finJobId) return
        var jobId = finJobId
        callModule(Ui.CORE_MODULE, "job", [jobId], function(raw) {
            var job = parseJson(raw)
            if (!job || job.ok !== true || jobId !== finJobId) return
            var st = String(job.state || "")
            var result = job.result || {}
            if (st === "done") {
                finClaimBusy = false
                finJobId = ""
                showFinLine(finJobGame, String(job.words || result.message || ""), String(result.state || "") === "landed" ? "good" : "pending")
                // Its row in the claims card says the same from this answer (0.8.2), not only once
                // the claims list asked below gets through: the core answers one call at a time,
                // and a list that waits too long behind the others is dropped. A first claim of the
                // game has no row yet: it gets one now (0.9), kept through the lists that follow.
                if (FinUi.acceptedState(result.state)) {
                    finClaims = FinUi.upsertClaim(finClaims, finJobGame, { state: result.state, number: result.number,
                        message: finLine, replay_cid: result.replay_cid, answer: result.answer, code: "",
                        can_retry: false, lost: false, unreachable: false }, finClaimBase(finJobGame))
                    holdClaim(finJobGame, true)
                }
                if (finIntent && finSheetGame() === finJobGame) {
                    finPatch({ done: true })
                    answerFinisherWith(FinUi.fromCore(result.answer, { ok: true, message: finLine,
                        replayCid: result.replay_cid, state: result.state, number: result.number }))
                }
                if (String(result.state || "") !== "landed") watchFinisherGame(finJobGame)
                refreshFinisherClaims()
                refreshCollections(null)
                return
            }
            if (st === "failed") {
                finClaimBusy = false
                finJobId = ""
                showFinLine(finJobGame, String(job.error || job.words || "Could not claim."), "bad")
                var forSheet = finIntent && finSheetGame() === finJobGame
                if (forSheet) {
                    // A run the referee turned down can't be tried again: the sheet only closes.
                    if (result.can_retry !== true) finPatch({ done: true })
                    // Paid for already (the core says): "working", so LNS Browser never pays twice.
                    answerFinisherWith(FinUi.fromCore(result.answer, { ok: true, message: finLine,
                        replayCid: result.replay_cid, state: FinUi.STATE_WORKING }))
                }
                refreshFinisherClaims()
                checkBalanceNow()
                // The sheet stays for Try again (unless it ended on an ok: false answer): its costs
                // and balance as they are now.
                if (forSheet && result.can_retry === true && finIntent && finIntent.done !== true && stubMode === "")
                    quoteFinisher(0, true)
                return
            }
            var step = String(job.step || "")
            if (step !== finJobStep) {
                // Each step may have paid: the sheet's balance is read again.
                if (finJobStep !== "" && stubMode === "") refreshFinisherBalance()
                finJobStep = step
            }
            showFinLine(finJobGame, FinUi.stepLine(job.step, job.words), "pending")
        }, 15000)
    }

    // Starts (or renews) the watch of one claim on its way; the others keep theirs.
    function watchFinisherGame(game) {
        var g = String(game || "")
        if (g === "") return
        var next = {}
        var k = Object.keys(finWatchUntil)
        for (var i = 0; i < k.length; i++) next[k[i]] = finWatchUntil[k[i]]
        next[g] = Date.now() + FinUi.POLL_FOR_MS
        finWatchUntil = next
        var seen = {}
        var w = Object.keys(finWatchedOnce)
        for (var j = 0; j < w.length; j++) seen[w[j]] = true
        seen[g] = true
        finWatchedOnce = seen
    }

    function stopWatchingFinisher(game) {
        var next = {}
        var k = Object.keys(finWatchUntil)
        for (var i = 0; i < k.length; i++) if (k[i] !== game) next[k[i]] = finWatchUntil[k[i]]
        finWatchUntil = next
    }

    // Whether a claim's row in the claims card shows the running claim's own line: while it runs,
    // and after its start or job failed (0.8.2): a Try again refused at the start (an older
    // helper, for one) saves nothing on the claim, so its words would show nowhere else.
    function finRowShowsRunLine(row) {
        var g = row ? String(row.gameId || "") : ""
        return g !== "" && finJobGame === g && finLine !== "" && (finClaimBusy || finLineTone === "bad")
    }

    function finWatching(game) {
        return finWatchUntil[String(game || "")] !== undefined
    }

    // The referee accepted: its copy shows under Your copies once it is in a block. Every claim
    // on its way is asked in turn, one call at a time.
    function watchFinisherCopy() {
        if (finWatchAsking) return
        var now = Date.now()
        var live = []
        var ended = false
        var k = Object.keys(finWatchUntil)
        for (var i = 0; i < k.length; i++) {
            if (now > finWatchUntil[k[i]]) {
                stopWatchingFinisher(k[i])
                ended = true
            } else live.push(k[i])
        }
        // A watch that ended: the list shows how each claim stands now (0.7.2). One call at a
        // time: the others are asked on the next turn.
        if (ended) {
            refreshFinisherClaims()
            return
        }
        if (live.length === 0) return
        var game = live[finWatchTurn % live.length]
        finWatchTurn = finWatchTurn + 1
        finWatchAsking = true
        finWatchGame = game
        callModule(Ui.CORE_MODULE, "finisher", ["status", JSON.stringify({ game_id: game })], function(raw) {
            finWatchAsking = false
            finWatchGame = ""
            var res = parseJson(raw)
            if (!res || res.ok !== true || !res.claim) return
            var c = res.claim
            // A new state (verified, sent, landed, or given up): the list is asked at once (0.9).
            var changed = FinUi.claimStateChanged(finClaims, c)
            // The claims card says what the sheet says, from this same answer (0.8.2): never
            // "on its way" under a sheet that says it landed, while the claims list asked below
            // waits behind the other calls (or is dropped when it waits too long).
            finClaims = FinUi.withClaim(finClaims, c)
            holdClaim(game, FinUi.acceptedState(c.state))
            if (changed && !finWatching(game)) refreshFinisherClaims()
            if (!finWatching(game)) return
            if (String(c.state || "") === "landed") {
                stopWatchingFinisher(game)
                showSheetLine(game, String(c.message || ""), "good")
                refreshFinisherClaims()
                refreshCollections(null)
            } else if (FinUi.acceptedState(c.state)) {
                // Still on its way: the referee's own words say where it is, in place of the
                // "Verified" line (0.9: one line, the newer state).
                if (String(c.note || "") !== "") showSheetLine(game, FinUi.onItsWayLine(c), "pending")
                // The referee lost it and it is being sent again: watched long enough, once, for
                // the core to give up (GIVE_UP_AFTER) and offer Try again (0.7.2).
                if (c.lost === true && finWatchRenewed[game] !== true) {
                    var renewed = {}
                    var r = Object.keys(finWatchRenewed)
                    for (var j = 0; j < r.length; j++) renewed[r[j]] = true
                    renewed[game] = true
                    finWatchRenewed = renewed
                    watchFinisherGame(game)
                }
                if (changed || String(c.note || "") !== "" || c.lost === true || c.unreachable === true) refreshFinisherClaims()
            } else {
                // The referee gave up on printing it, or no longer has it: the claims card says
                // why and offers Try again.
                stopWatchingFinisher(game)
                refreshFinisherClaims()
            }
        }, 20000)
    }

    // "Check now" on a copy still on its way: ask the referee and the chain once.
    function checkFinisherNow(gameId) {
        if (!gameId || finCheckingGame !== "") return
        finCheckingGame = String(gameId)
        var game = finCheckingGame
        callModule(Ui.CORE_MODULE, "finisher", ["status", JSON.stringify({ game_id: game })], function(raw) {
            var res = parseJson(raw)
            finCheckingGame = ""
            var c = res && res.ok === true && res.claim ? res.claim : null
            // Its row says what the core just said (0.8.2).
            if (c) {
                finClaims = FinUi.withClaim(finClaims, c)
                holdClaim(game, FinUi.acceptedState(c.state))
            }
            if (c && String(c.state || "") === "landed") refreshCollections(null)
            // The referee lost it and it is being sent again: watched, so the resends go on and
            // Try again shows once the core gives up (0.7.2).
            else if (c && c.lost === true && FinUi.acceptedState(c.state) && !finWatching(game)) watchFinisherGame(game)
            refreshFinisherClaims()
        }, 20000)
    }

    function refreshFinisherClaims() {
        callModule(Ui.CORE_MODULE, "finisher", ["claims", "{}"], function(raw) {
            var res = parseJson(raw)
            if (!res || res.ok !== true || !Array.isArray(res.claims)) return
            takeFinisherClaims(res.claims)
        }, 15000)
    }

    // What a claim's row starts from when the list has none yet: the sheet's game title and NFT.
    function finClaimBase(game) {
        var g = String(game || "").toLowerCase()
        var q = finIntent && finSheetGame() === g ? finIntent.quote : null
        var title = q && typeof q.title === "string" && q.title !== "" ? q.title
            : (finIntent && finSheetGame() === g ? String(finIntent.title || "") : "")
        return { title: title, completion: q !== null && q !== undefined && q.nft === "completion" }
    }

    // Keeps (`on`) or lets go of a claim's row against older claims lists (0.9).
    function holdClaim(game, on) {
        var g = String(game || "").toLowerCase()
        if (g === "") return
        var next = {}
        var k = Object.keys(finClaimHeld)
        for (var i = 0; i < k.length; i++) if (k[i] !== g) next[k[i]] = finClaimHeld[k[i]]
        if (on === true) next[g] = Date.now() + FinUi.CLAIM_HOLD_MS
        finClaimHeld = next
    }

    function heldClaimGames() {
        var now = Date.now()
        var out = {}
        var k = Object.keys(finClaimHeld)
        for (var i = 0; i < k.length; i++) if (finClaimHeld[k[i]] > now) out[k[i]] = true
        return out
    }

    function takeFinisherClaims(incoming) {
        var claims = FinUi.mergeClaims(finClaims, incoming, heldClaimGames())
        finClaims = claims
        finClaimsRead = true
        // Copies still on its way (Pioneers was closed meanwhile): each is asked until it
        // lands, once a session, all at once. A claim the referee lost is always watched: the
        // core sends it again on each check and offers Try again when it gives up (0.7.2).
        for (var i = 0; i < claims.length; i++) {
            var row = FinUi.claimRow(claims[i])
            if (!row.onItsWay || row.gameId === "" || finWatching(row.gameId)) continue
            if (finWatchedOnce[row.gameId] !== true || row.lost) watchFinisherGame(row.gameId)
        }
    }

    // Who the sheet's Get test LEZ asks the faucet to pay: the main Pioneers account (the sheet's)
    // by its initial key, the way the first steps' faucet field names it; "" when the app doesn't
    // know that account's key (the core then pays it by its own default, the same initial key).
    // Never the plain account: the faucet can't pay an account new on chain by it.
    function finisherFaucetTarget() {
        var account = Ui.stripAccountPrefix(finSheet ? finSheet.account : "")
        var key = String(builtinPublicInitialKey || "").trim()
        if (account === "" || key === "" || account !== Ui.stripAccountPrefix(builtinPublicAccount)) return ""
        return Ui.defaultFaucetAccount(false, builtinPublicAccount, key, builtinPublicAccount)
    }

    // Short of LEZ on the sheet: the same faucet as the first steps, to the main account.
    function finisherFaucet() {
        if (!finSheet || finFaucetBusy) return
        if (faucetUrl === "") { finFaucetLine = "The faucet isn't set up yet."; return }
        finFaucetBusy = true
        finFaucetLine = "Asking the faucet…"
        // Asked as the first steps ask for the main account (0.7.2): by its initial key, which
        // pays an account never used on chain too. Not known here: the core's own default.
        var target = finisherFaucetTarget()
        var ask = { url: faucetUrl }
        if (target !== "") ask.account = target
        var account = finSheet.account
        callModule(Ui.CORE_MODULE, "faucet", [JSON.stringify(ask)], function(raw) {
            finFaucetBusy = false
            var res = parseJson(raw)
            if (res && res.ok === true) {
                markFaucetClaimed(target !== "" ? target : account, res.amount)
                finFaucetLine = FinUi.FAUCET_SENT_LINE
                refreshBalancesAfterFaucet()
            } else {
                finFaucetLine = ColUi.replyError(res, "Could not claim from the faucet.")
            }
        }, 25000)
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

    function runLater(fn, ms) {
        var t = oneShotTimer.createObject(root, { interval: Math.max(1, ms) })
        t.thenFn = fn
        t.start()
    }

    function ensureSdk() {
        if (sdkInst) return sdkInst
        sdkInst = SDK.create({
            wallets: Ui.CANDIDATE_WALLETS,
            call: function(moduleName, method, args, cb, ms) {
                return root.callModule(moduleName, method, args, cb, ms)
            },
            later: function(fn, ms) { root.runLater(fn, ms) },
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
        return Ui.plainAnswer(cur)
    }

    function setFaucetFieldAddress(addr) {
        if (faucetOther) return
        var next = String(addr || "")
        faucetFieldAddress = next
        if (typeof faucetAddressField !== "undefined" && faucetAddressField && faucetAddressField.text !== next) {
            faucetAddressField.text = next
        }
    }

    // Is `target` this wallet's own account, by its address or its initial key?
    function ownFaucetTarget(target) {
        var t = String(target || "").trim()
        return t === "" || t === builtinPublicInitialKey || Ui.stripAccountPrefix(t) === Ui.stripAccountPrefix(builtinPublicAccount)
    }

    function markFaucetClaimed(target, amount) {
        var key = String(target || "").trim()
        var nextMap = {}
        var keys = Object.keys(faucetClaimedMap || {})
        for (var i = 0; i < keys.length; i++) {
            nextMap[keys[i]] = faucetClaimedMap[keys[i]]
        }
        if (key !== "") nextMap[key] = true
        if (!usingNamesWallet && ownFaucetTarget(key)) {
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
        if (portraitSeed === "") portraitSeed = PortUi.randomSeed(Math.random)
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
        finRandomPictureCompletions = defNet.randomPictureCompletions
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
            } else if (Stub.isSheetStubMode(stubMode)) {
                // Another app's proof request (0.9): the sheet's buttons pressed as a person would.
                runSheetStubScript()
            } else if (FinUi.isFinisherStubMode(stubMode)) {
                // A person who never entered the room finished a game in LNS Browser.
                activeTab = ColUi.TAB_COLLECTIONS
                refreshCollections(function() {
                    var m = stubMode
                    if (m === "finisher-list" || m === "finisher-landed" || m === "finisher-retry" || m === "finisher-unreachable"
                        || m === "completion-copy") return
                    // Try again on a claim stopped at its run record, with the proving tools not installed.
                    finisherIntentArrived("stub-request-1", Stub.stubFinisherParams(m), "LNS Browser")
                    if (m === "finisher-claiming" || m === "finisher-accepted" || m === "finisher-refused"
                        || m === "finisher-duplicate" || m === "finisher-stopped" || m === "finisher-ended") approveFinisher()
                    // LNS Browser asks again while the claim runs: answered "working", nothing new starts.
                    if (m === "finisher-duplicate") finisherIntentArrived("stub-request-2", Stub.stubFinisherParams(m), "LNS Browser")
                })
            } else if (PortUi.isPortraitsStubMode(stubMode)) {
                activeTab = ColUi.TAB_PORTRAITS
                portraitSeed = PortUi.STUB_SEED
                if (stubMode !== "portraits-empty") {
                    generatePortraits("generate", function() {
                        if (stubMode === "portraits-big") openPortrait(4)
                        if (stubMode === "portraits-handoff") makeCollectionFromPortraits()
                    })
                }
            } else if (ColUi.isViewStubMode(stubMode)) {
                // The item and collection views (0.8.1), opened as a press on a card or row would.
                activeTab = ColUi.TAB_COLLECTIONS
                refreshCollections(function() {
                    if (Stub.stubViewHolding(stubMode) !== "") openCopyView(Stub.stubViewHolding(stubMode), "copies")
                    else if (Stub.stubViewConfig(stubMode) !== "") openCollectionView(Stub.stubViewConfig(stubMode))
                    // The Completion copy's screen shows its Details unfolded (the Finisher one folded).
                    if (stubMode === "copy-view" && typeof copyViewDetails !== "undefined") copyViewDetails.open = true
                    if (stubMode.indexOf("copy-send") === 0 && stubMode !== "copy-sending" || stubMode === "copy-sent") {
                        openSend()
                        if (Stub.stubSendTo(stubMode) !== "") runLater(function() { sendCard.checkFor(Stub.stubSendTo(stubMode)) }, 100)
                        if (stubMode === "copy-sent") runLater(function() { sendCard.send() }, 400)
                    }
                })
            } else if (ColUi.isCollectionStubMode(stubMode)) {
                activeTab = ColUi.TAB_COLLECTIONS
                refreshCollections(function() {
                    if (stubMode === "claiming") {
                        var second = mergedCollections.length > 1 ? mergedCollections[1] : null
                        colClaimBusy = true
                        colClaimConfig = second ? second.config : ""
                        colClaimName = second ? second.name : "Midnight Relay"
                        colClaimLine = ColUi.claimStatusLine("claiming", colClaimName, 0, "")
                    } else if (stubMode === "collections-claimed") {
                        colClaimLine = ColUi.claimStatusLine("done", "Midnight Relay", 2, "")
                    } else if (stubMode === "add-form" || stubMode === "add-form-prover") {
                        // "add-form-prover" (0.8.0): the same form without the proving tools.
                        addFormOpen = true
                        addName = "Orbit Postcards"
                        addCopies = "12"
                        addPictureMode = "file"
                        addPicturePath = "/home/example/Pictures/orbit.png"
                        loadLocalPicturePreview(addPicturePath)
                    } else if (stubMode === "add-form-multi") {
                        addFormOpen = true
                        addName = "Pioneer Faces"
                        addCopies = "104"
                        addPictureMode = "files"
                        var facePaths = []
                        for (var fi = 104; fi >= 1; fi--) facePaths.push("file:///home/example/Pictures/faces/face-" + fi + ".png")
                        checkCollectionPictures(ColUi.sortPicturePaths(facePaths))
                    } else if (stubMode === "collections-claimed-percopy") {
                        colClaimLine = ColUi.claimStatusLine("done", "Pioneer Faces", 3, "")
                        // The item view of the copy just claimed, with its own picture (0.8.1).
                        var faces = heldCopies.length > 0 ? heldCopies[heldCopies.length - 1] : null
                        if (faces) openCopyView(faces.holding, "copies")
                    } else if (stubMode === "add-resume") {
                        // The Resume banner after the first press of Discard.
                        discardArmed = true
                    } else if (stubMode === "add-pending") {
                        addFormOpen = true
                        addName = "Orbit Postcards"
                        addCopies = "12"
                        addPictureMode = "file"
                        addPicturePath = "/home/example/Pictures/orbit.png"
                        addBusy = true
                        addLine = ColUi.addStatusLine("upload", "Orbit Postcards", "")
                    } else if (stubMode === "add-done") {
                        addDoneLine = ColUi.addStatusLine("done", "Orbit Postcards", "")
                    } else if (stubMode === "faucet-refused") {
                        colClaimRefused = true
                        colClaimError = "This account already received claim fees for this collection."
                        colClaimLastItem = mergedCollections.length > 1 ? mergedCollections[1] : null
                    } else if (stubMode === "add-error-prover") {
                        // 0.8.0: an add that went wrong, with the form closed and no proving tools.
                        addError = ColUi.CREATE_NOT_STARTED_LINE
                    } else if (stubMode === "claim-refused-prover") {
                        // 0.8.0: a claim refusal above a list that could not be loaded, no proving tools.
                        colClaimRefused = true
                        colClaimError = "Could not check your copy of this collection on chain. Nothing was sent. Try again in a minute."
                        colClaimLastItem = Stub.stubRefusedClaimItem()
                    }
                })
            }
            // 2. Use the wallet picked with nothing probed yet (the built-in one) at once, and probe
            //    the candidate wallets through Names Wallet SDK in the background. Without Names
            //    installed that probe waits about 3.5 minutes for an answer; Claim and Enter must
            //    not wait for it (0.7.1).
            var s = ensureSdk()
            selectWalletModule(Ui.pickStartupWallet([]).module)
            s.listWallets(function(probed) {
                var hasNames = false
                for (var i = 0; i < probed.length; i++) {
                    if (probed[i] && probed[i].module === Ui.NAMES_MODULE && SDK.speaks(probed[i].sdk_version)) {
                        hasNames = true
                    }
                }
                namesWalletAvailable = hasNames
                // Switching forgets the wallet and its open requests: only when nothing runs.
                var pick = Ui.pickStartupWallet(probed)
                if (pick.module !== activeWalletModule && !anyBusy) selectWalletModule(pick.module)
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
                adoptCollectionJob(st.collection_job || st.active_job)
                // Core 0.3.2 answers at once: balances, holding and room are as of its last sync.
                var view = Ui.coreSyncView(st)
                coreAnswered = true
                coreSync = view
                if (view.error !== "") networkFailed = true
                else if (networkFailed && !view.running) { networkFailed = false; readAgainWhatFailed() }
                if (balanceCheckAskedMs > 0 && !usingNamesWallet
                        && ((Number(st.synced_at_ms) || 0) >= balanceCheckAskedMs
                            || (view.error !== "" && !view.running && (view.finishedMs === 0 || view.finishedMs >= balanceCheckAskedMs))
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
                applyRoomEntry(st.room_entry)
                coreView = Ui.walletSnapshot({
                    publicBalance: st.balances ? st.balances["public"] : "0",
                    privateBalance: st.balances ? st.balances["private"] : "0",
                    pendingPrivate: st.balances ? st.balances.pending_private_native : "0",
                    holdsNft: !!(st.holding && st.holding.holds_nft === true),
                    entered: !!(st.room && st.room.entered === true),
                    fresh: view.known && view.fresh
                })
                // The address field follows the address in use, but never drops one being typed.
                var draftUntouched = faucetSettingDraft === faucetUrl
                faucetUrl = String(st.faucet_url || "")
                if (draftUntouched) faucetSettingDraft = faucetUrl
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
                if (st.prover) installBundledHelperQuietly()
                if (st.prover) {
                    proverReady = st.prover.ready === true
                    helperOutdated = st.helper_outdated === true || st.prover.helper_outdated === true
                    proverInstallConfigured = st.prover.install_configured === true
                    proverMessage = String(st.prover.message || "")
                } else {
                    helperOutdated = st.helper_outdated === true
                }
                if (!usingNamesWallet) checkTxWatch()
            }
            if (onDone) onDone()
        })
    }

    /// The core's word on a room entry sent before this opening (0.7.2).
    function applyRoomEntry(entry) {
        var was = entryOnItsWay
        entryOnItsWay = !usingNamesWallet && !roomEntered && !!entry && entry.on_its_way === true
        if (usingNamesWallet || entryOnItsWay || enterBusy) return
        if (!roomEntered && !roomFull && entry && entry.proof && entry.proof.request && String(entry.proof.request) !== proofEntrySentFor) {
            followRoomProof(entry.proof)
            return
        }
        if (roomEntered) {
            if (!was) return
            enterIsProblem = false
            enterLine = ""
            refreshRoomList()
        } else if (entry && entry.error && (was || (!activeProofReq && !activeEnterReq))) {
            // Also when it ended while the app was closed: Try again needs its reason.
            enterIsProblem = true
            enterLine = String(entry.error)
            activeProofReq = null
            activeEnterReq = { state: "failed", phase: "post", error: enterLine }
            // Others may have entered meanwhile: "You would be #N" follows the list.
            refreshRoomList()
        }
    }

    /// Goes on with a room proof this page didn't start (it was closed and opened again), or whose
    /// approval was never answered: it was approved together with the entry, and is paid for (0.7.2).
    function followRoomProof(proof) {
        enterIsProblem = false
        enterOfferBuiltin = false
        activeEnterReq = null
        enterLastPartId = ""
        enterPartStartedMs = Date.now()
        enterElapsedSeconds = 0
        enterBusy = true
        enterLine = "Your room proof is already being made. Going on with it…"
        enterAttempt = enterAttempt + 1
        var attempt = enterAttempt
        connectWalletForAction("Enter the Logos Pioneers room with your public account", function() {
            if (attempt !== enterAttempt) return
            pendingProofRequest = null
            pendingProofMessage = String(proof.message || "")
            activeProofReq = proof
            syncEnterPartTimer(proof, null)
            enterLine = Ui.enterStatusLine(proof, null, usingNamesWallet)
        }, function(words) {
            if (attempt !== enterAttempt) return
            enterBusy = false
            enterIsProblem = true
            enterLine = words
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
        // Never ahead of a collections refresh, nor a second status behind a slow one.
        if (collectionsLoading || Date.now() - walletPollSentMs < 30000) return
        if (txWatch && txWatch.kind === "enter" && !roomLoading) refreshRoomList()
        if (usingNamesWallet) {
            refreshActiveWalletBalances()
            return
        }
        walletPollSentMs = Date.now()
        refreshCoreStatus(function() { walletPollSentMs = 0 })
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
            roomUnread = 0
            roomError = ""
            return
        }
        roomLoading = true
        roomError = ""
        Ui.loadRoomEntries(moduleRpcCall, roomProgram, function(res) {
            roomLoading = false
            if (res && res.ok) {
                var unread = res.unread || []
                roomEntries = Ui.keepUnreadEntries(roomEntries, res.entries, unread)
                roomUnread = unread.length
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
                roomError = (res && res.error) ? Ui.plainError(res.error) : "Could not read the room."
            }
        })
    }

    // The network is back after its errors: what failed is read again.
    function readAgainWhatFailed() {
        if (artState === "error") loadCollectionArt()
        if (roomError !== "" && !roomLoading) refreshRoomList()
        if (collectionsError !== "" && !collectionsLoading) refreshCollections(null)
    }

    // ── Connect wallet via SDK (with in-app approval for built-in wallet) ────

    // onFailed(words): the wallet couldn't be connected (each press ends in a plain result; 0.7.1).
    function connectWalletForAction(reason, onConnected, onFailed) {
        var s = ensureSdk()
        if (walletConnected && activePublicAccount !== "") {
            onConnected()
            return
        }
        // One approval runs the action once. The approve button (approvePendingAccess) and the connect
        // "done" callback both report the same approval; one claim press made two claims before (2026-12-17).
        // The first answer settles it: an approval runs the action, a refusal or error reports once.
        var fired = false
        // The SDK calls `waiting` again on each read while the request is open: approve it once.
        var asked = false
        var runOnce = function() {
            if (fired) return
            fired = true
            onConnected()
        }
        var failOnce = function(words) {
            if (fired) return
            fired = true
            var line = String(words || "Could not connect the wallet.")
            walletProblem = line
            if (onFailed) onFailed(line)
        }
        s.connect(reason, {}, {
            waiting: function(req) {
                if (!usingNamesWallet && req && req.request && !asked) {
                    asked = true
                    pendingAccessRequest = {
                        id: req.request,
                        reason: reason,
                        onApproved: runOnce,
                        onFailed: failOnce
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
                } else {
                    var plain = "The wallet wasn't connected. Press the button to try again."
                    failOnce(usingNamesWallet ? (SDK.requestLine(req, "the connection") || plain) : plain)
                }
            },
            failed: function(err) {
                failOnce((err && err.error) || "Could not connect the wallet.")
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
                if (req.onFailed) req.onFailed(res.error)
            }
        })
    }

    function rejectPendingAccess() {
        if (!pendingAccessRequest) return
        var id = pendingAccessRequest.id
        pendingAccessRequest = null
        callModule(Ui.CORE_MODULE, "reject_request", [id], function() {})
    }

    // ── Proof requests from other apps (0.9, LP-0001 T4) ─────────────────────
    // Another app asked logos_pioneers_core for a membership proof and brought this app forward.
    // The sheet says who asks and what each side learns before anything is proved; Approve or
    // Not now answers it, and Back returns the person to that app. Calls: Ui.proofSheetCall.

    function pollProofRequests() {
        // One read at a time; one that never answered is given up after 30 s.
        if (sheetPollSentMs > 0 && Date.now() - sheetPollSentMs < 30000) return
        var c = Ui.proofSheetCall("pending")
        sheetPollSentMs = Date.now()
        callModule(c.module, c.method, c.args, function(raw) {
            sheetPollSentMs = 0
            var res = Ui.readProofRequests(raw, Date.now(), Ui.APP_NAME)
            if (res.ok) applyProofRequests(res.items)
        }, 15000)
    }

    function applyProofRequests(items) {
        var now = Date.now()
        sheetNowMs = now
        var open = []
        for (var i = 0; i < items.length; i++) {
            if (sheetAnswered[items[i].id] !== true) open.push(items[i])
        }
        // The request on the sheet ended before it was answered here: expired, or withdrawn.
        if (sheetReq !== null && sheetPhase === "ask" && !Ui.hasProofRequest(open, sheetReq.id)) {
            var gone = sheetReq
            clearProofSheet()
            sheetPhase = "gone"
            sheetGoneLine = Ui.requestGoneLine(gone.app, Ui.requestExpired(gone, now))
        }
        var answered = sheetPhase === "done" || sheetPhase === "failed" || sheetPhase === "declined"
        var free = sheetReq === null || (answered && sheetLeft)
        if (free && open.length > 0) openProofSheet(open[0])
        var more = 0
        for (var j = 0; j < open.length; j++) {
            if (sheetReq === null || open[j].id !== sheetReq.id) more++
        }
        sheetMore = more
    }

    function openProofSheet(req) {
        clearProofSheet()
        sheetReq = req
        sheetPhase = "ask"
        topupLine = ""
        topupTone = ""
        // The balance and the proving tools as they are now, for the cost and the buttons.
        if (!usingNamesWallet) refreshCoreStatus(null)
        // The page is held with the sheet at its top while it asks (the Binding by `flick`).
    }

    function clearProofSheet() {
        sheetReq = null
        sheetPhase = ""
        sheetLine = ""
        sheetLineTone = ""
        sheetDetail = ""
        sheetFailCode = ""
        sheetGoneLine = ""
        sheetBackLine = ""
        sheetLeft = false
        sheetProgressUnknown = false
        sheetProgressSentMs = 0
    }

    function markSheetAnswered(id) {
        var m = {}
        for (var k in sheetAnswered) m[k] = sheetAnswered[k]
        m[id] = true
        sheetAnswered = m
    }

    function approveAppRequest() {
        if (sheetReq === null || sheetPhase !== "ask" || !proofSheet || !proofSheet.canApprove) return
        var req = sheetReq
        sheetPhase = "approving"
        sheetLine = Ui.PROOF_SHEET_STARTING_LINE
        sheetLineTone = ""
        var c = Ui.proofSheetCall("approve", req.id)
        callModule(c.module, c.method, c.args, function(raw) {
            if (sheetReq === null || sheetReq.id !== req.id || sheetPhase !== "approving") return
            var res = Ui.readApproveReply(raw, req.app)
            if (res.ok) {
                markSheetAnswered(req.id)
                applySheetStatus(res.status)
                if (!Ui.proofSheetCallable("progress", stubMode !== "")) {
                    sheetProgressUnknown = true
                    sheetLine = Ui.progressUnknownLine(req.app)
                }
            } else if (res.ended) {
                // The press ended it (no proving tools, say): the app hears the same code.
                markSheetAnswered(req.id)
                applySheetStatus({ state: "failed", code: res.code })
            } else if (res.gone) {
                markSheetAnswered(req.id)
                clearProofSheet()
                sheetPhase = "gone"
                sheetGoneLine = res.line
            } else {
                // Nothing started and the request still waits: say why, and read the tools and
                // the balance again (they may be why).
                sheetPhase = "ask"
                sheetLine = res.line
                sheetLineTone = "bad"
                if (!usingNamesWallet) refreshCoreStatus(null)
            }
        }, 30000)
    }

    function applySheetStatus(status) {
        var p = Ui.proofSheetProgress(status, proofSheet ? proofSheet.appLabel : (sheetReq !== null ? sheetReq.app : ""), topupOfferedNow, Date.now())
        sheetPhase = p.phase
        sheetLine = p.line
        sheetLineTone = p.tone
        sheetDetail = p.detail
        sheetFailCode = p.phase === "failed" && status && status.code ? String(status.code) : ""
        // The fees were spent, or the reason may be the balance: read the wallet again.
        if (p.phase !== "progress" && !usingNamesWallet) refreshCoreStatus(null)
    }

    function pollSheetProgress() {
        if (sheetReq === null || sheetPhase !== "progress" || sheetProgressUnknown) return
        if (sheetProgressSentMs > 0 && Date.now() - sheetProgressSentMs < 30000) return
        var req = sheetReq
        if (!Ui.proofSheetCallable("progress", stubMode !== "")) {
            sheetProgressUnknown = true
            sheetLine = Ui.progressUnknownLine(req.app)
            return
        }
        var c = Ui.proofSheetCall("progress", req.id)
        sheetProgressSentMs = Date.now()
        callModule(c.module, c.method, c.args, function(raw) {
            sheetProgressSentMs = 0
            if (sheetReq === null || sheetReq.id !== req.id || sheetPhase !== "progress") return
            var res = Ui.readProgressReply(raw)
            if (res.missing || res.gone) {
                // No read of it (an unknown method), or the core no longer has it: stop following.
                sheetProgressUnknown = true
                sheetLine = Ui.progressUnknownLine(req.app)
            } else if (res.ok) {
                applySheetStatus(res.status)
            }
        }, 15000)
    }

    function declineAppRequest() {
        if (sheetReq === null || sheetPhase !== "ask") return
        var req = sheetReq
        sheetPhase = "declining"
        sheetLine = Ui.PROOF_SHEET_TELLING_LINE
        sheetLineTone = ""
        var c = Ui.proofSheetCall("reject", req.id)
        callModule(c.module, c.method, c.args, function(raw) {
            if (sheetReq === null || sheetReq.id !== req.id || sheetPhase !== "declining") return
            var res = Ui.readRejectReply(raw, req.app)
            if (res.ok) {
                markSheetAnswered(req.id)
                sheetPhase = "declined"
                sheetLine = res.line
                sheetLineTone = ""
            } else if (res.gone) {
                markSheetAnswered(req.id)
                clearProofSheet()
                sheetPhase = "gone"
                sheetGoneLine = res.line
            } else {
                sheetPhase = "ask"
                sheetLine = res.line
                sheetLineTone = "bad"
            }
        }, 15000)
    }

    // Brings the asking app forward (Basecamp's basecamp.apps.launch, listed under `uses`): by
    // its module name; the words use its label. "ok means you are there": the line then goes.
    function backToRequester() {
        if (sheetReq === null) return
        var req = sheetReq
        var app = req.app
        var label = proofSheet ? proofSheet.appLabel : app
        sheetLeft = true
        var b = resolveBridge()
        if (b && b.request) {
            sheetBackLine = Ui.openingAppLine(label)
            b.request("basecamp.apps.launch", { app: app }, function(reply) {
                if (sheetReq !== req) return
                sheetBackLine = Ui.launchCameForward(reply) ? "" : "Open " + label + " from Basecamp's menu."
            })
        } else {
            sheetBackLine = "Open " + label + " from Basecamp's menu."
        }
    }

    function closeProofSheet() {
        if (sheetPhase === "gone") {
            sheetPhase = ""
            sheetGoneLine = ""
            return
        }
        if (sheetPhase !== "done" && sheetPhase !== "failed" && sheetPhase !== "declined") return
        clearProofSheet()
        // Another request may be waiting behind this one.
        pollProofRequests()
    }

    // Practice data only (stubMode "sheet-*", "topup-*"): presses the sheet's buttons in order.
    function runSheetStubScript() {
        var s = Stub.sheetStubScript(stubMode)
        runLater(function() {
            if (s.wallet && typeof walletCard !== "undefined") {
                flick.contentY = Math.max(0, Math.min(flick.contentHeight - flick.height, walletCard.y + mainCol.y - 24))
            }
            if (s.topup) requestTopup()
            if (s.approve) approveAppRequest()
            if (s.decline) declineAppRequest()
            if (s.back) runLater(function() { backToRequester() }, 2500)
        }, 1200)
    }

    // ── Get a top-up (an owner-only core call to the faucet's top-up route) ──

    // The route's amount and limits for the words: once when the button is offered, and again
    // after a press (`again`). Never on a timer: the core asks the faucet over the network.
    function loadTopupInfo(again) {
        if (!Ui.proofSheetCallable("topupInfo", stubMode !== "")) return
        if (topupInfoAsked && again !== true) return
        topupInfoAsked = true
        var c = Ui.proofSheetCall("topupInfo")
        callModule(c.module, c.method, c.args, function(raw) {
            var info = Ui.readTopupInfo(raw)
            if (info.ok) {
                topupInfo = info
                if (info.nextMs > 0) topupNextMs = info.nextMs
            }
        }, 20000)
    }

    function requestTopup() {
        if (topupBusy) return
        topupBusy = true
        topupTone = ""
        topupLine = Ui.TOPUP_ASKING_LINE
        if (!Ui.proofSheetCallable("topup", stubMode !== "")) {
            topupBusy = false
            topupTone = "bad"
            topupLine = Ui.TOPUP_NOT_YET_LINE
            return
        }
        var before = currentWalletSnapshot()
        var publicBefore = publicBalance
        var c = Ui.proofSheetCall("topup")
        callModule(c.module, c.method, c.args, function(raw) {
            topupBusy = false
            var res = Ui.readTopupReply(raw, topupInfo)
            topupLine = res.line
            topupTone = res.ok ? "good" : "bad"
            if (res.ok) {
                topupBeforePublic = publicBefore
                topupAmount = res.amount
                topupWaiting = true
                if (res.nextMs > 0) topupNextMs = res.nextMs
                watchTx("faucet", before)
                refreshBalancesAfterFaucet()
            }
            // Today's count and the pause may have changed.
            if (!res.missing) loadTopupInfo(true)
        }, 30000)
    }

    // A sent top-up's "on its way" line becomes "Arrived" once the public balance went up.
    function noteTopupArrival() {
        if (topupWaiting && Ui.topupArrived(topupBeforePublic, publicBalance)) {
            topupWaiting = false
            topupTone = "good"
            topupLine = Ui.topupArrivedLine(topupAmount)
        }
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
                // Someone else's account: nothing to watch for here, and this wallet's own claim stays open (0.10.8).
                if (!usingNamesWallet && !ownFaucetTarget(target)) {
                    faucetState = "arrived"
                    faucetLine = "Sent to " + Ui.shortAccount(target) + ". It gets there in about a minute."
                    return
                }
                faucetState = "waiting"
                faucetLine = Ui.faucetStatusLine(faucetUrl, "waiting", res)
                watchTx("faucet", before)
                refreshBalancesAfterFaucet()
            } else {
                faucetState = "error"
                faucetLine = MintUi.faucetWords(res)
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
        // One press, one claim: busy (and a line) at once, also while the wallet connects (0.7.1).
        if (claimBusy) return
        claimIsProblem = false
        claimOfferBuiltin = false
        claimStartedNeedsShield = claimNeedsShieldNow
        claimLastPartId = ""
        claimPartStartedMs = Date.now()
        claimElapsedSeconds = 0
        activeClaimReq = null
        claimBusy = true
        claimLine = "Connecting your wallet…"
        claimAttempt = claimAttempt + 1
        var attempt = claimAttempt
        connectWalletForAction("Claim a free Logos Pioneers NFT into your private account", function() {
            if (attempt !== claimAttempt) return
            if (!activePrivateAccount) {
                claimBusy = false
                claimIsProblem = true
                claimLine = "No private account was shared by this wallet."
                activeClaimReq = { state: "failed", phase: claimStartedNeedsShield ? "shield" : "prove", error: claimLine }
                if (usingNamesWallet) claimOfferBuiltin = true
                return
            }
            claimLine = "Preparing your claim…"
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
        }, function(words) {
            if (attempt !== claimAttempt) return
            claimBusy = false
            claimIsProblem = true
            claimLine = words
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
        // One press, one proof: busy (and a line) at once, also while the wallet connects (0.7.1).
        if (enterBusy) return
        activeProofReq = null
        activeEnterReq = null
        enterLastPartId = ""
        enterPartStartedMs = Date.now()
        enterElapsedSeconds = 0
        enterBusy = true
        enterLine = "Connecting your wallet…"
        enterAttempt = enterAttempt + 1
        var attempt = enterAttempt
        connectWalletForAction("Enter the Logos Pioneers room with your public account", function() {
            if (attempt !== enterAttempt) return
            enterLine = "Preparing membership proof…"
            var reqObj = Ui.buildMembershipProofRequest(currentConfigObject(), activePublicAccount, roomMessage)
            ensureSdk().call("request_membership_proof", [JSON.stringify(reqObj)], function(val) {
                if (attempt !== enterAttempt) return
                activeProofReq = val
                syncEnterPartTimer(val, null)
                enterLine = Ui.enterStatusLine(val, null, usingNamesWallet)
                pendingProofMessage = roomMessage
                if (!usingNamesWallet && val && val.request) {
                    pendingProofRequest = val
                    // Built-in wallet: pressing "Prove and enter" IS the approval (summary is inline).
                    approveProofAndEnterSheet()
                } else {
                    ensureSdk().open()
                }
            }, function(err) {
                if (attempt !== enterAttempt) return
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
        }, function(words) {
            if (attempt !== enterAttempt) return
            enterBusy = false
            enterIsProblem = true
            enterLine = words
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
                // One may be running after all (a late answer, or the page was opened again).
                refreshCoreStatus(null)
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
        // One status call at a time; one that never answered is given up after 30 s (0.7.1).
        if (proofPollInFlightSinceMs > 0 && Date.now() - proofPollInFlightSinceMs < 30000) return
        var reqId = String(activeProofReq.request)
        proofPollInFlightSinceMs = Date.now()
        ensureSdk().call("membership_proof_status", [reqId], function(val) {
            proofPollInFlightSinceMs = 0
            // A reply for a proof no longer followed, or whose entry was already sent: ignored.
            if (!activeProofReq || String(activeProofReq.request || "") !== reqId) return
            if (proofEntrySentFor === reqId) return
            activeProofReq = val
            syncEnterPartTimer(val, activeEnterReq)
            enterLine = Ui.enterStatusLine(val, activeEnterReq, usingNamesWallet)
            var st = val && val.status ? String(val.status.state || "") : ""
            if (st === "ready" && val.status.proof && val.status.proof.slot) {
                var slotHex = String(val.status.proof.slot)
                proofEntrySentFor = reqId
                activeProofReq = null
                submitRoomEnterCall(slotHex, pendingProofMessage)
            } else if (st === "ready") {
                enterBusy = false
                enterIsProblem = true
                enterLine = Ui.PROOF_WITHOUT_SLOT_LINE
                activeProofReq = { state: "failed", status: { state: "failed", plain_message: enterLine } }
            } else if (st === "failed" || st === "rejected" || st === "cancelled" || st === "expired") {
                enterBusy = false
                enterIsProblem = st === "failed"
                // Refused as already in, or full: the page was behind, so read both again (0.7.2).
                var code = String((val.status && val.status.code) || "")
                if (code === "ALREADY_ENTERED" || code === "ROOM_FULL") {
                    refreshCoreStatus(null)
                    refreshRoomList()
                }
                // The next status read goes on with that proof.
                if (code === "PROOF_ON_ITS_WAY") refreshCoreStatus(null)
            }
        }, function(err) {
            proofPollInFlightSinceMs = 0
            if (!activeProofReq || String(activeProofReq.request || "") !== reqId) return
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
                if (enterIsProblem) refreshRoomList()
                if (req.state === "done") {
                    watchTx("enter")
                    roomEntered = true
                    inspectStepId = ""
                    if (req.result && req.result.number) myEntryNumber = Number(req.result.number)
                    if (req.result && req.result.message !== undefined) myEntryMessage = String(req.result.message || "")
                    else myEntryMessage = pendingProofMessage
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

    /// A file shipped in this app's qml/bundled folder, resolved beside this page ("" if not a file).
    function bundledFile(file) {
        var url = String(Qt.resolvedUrl("bundled/" + file))
        return url.indexOf("file:///") === 0 ? decodeURIComponent(url.substring(7)) : ""
    }

    /// The install job's args: this package's helper (0.7.0 ships it inside) when there is one.
    function installArgs(helperOnly) {
        var bundled = Ui.bundledHelperArgs(bundledFile(Ui.BUNDLED_HELPER.file), Ui.BUNDLED_HELPER.sha256)
        var args = {}
        if (bundled) args.bundled_helper = bundled
        if (helperOnly) args.helper_only = true
        return args
    }

    /// Once per opening: puts the helper that came with this version in place (the core keeps the
    /// installed one when it is the same file or newer). Downloads nothing, says nothing.
    property bool helperAutoTried: false
    function installBundledHelperQuietly() {
        if (helperAutoTried || stubMode !== "") return
        var args = installArgs(true)
        if (!args.bundled_helper) return
        helperAutoTried = true
        callModule(Ui.CORE_MODULE, "start", ["install", JSON.stringify(args)], function(raw) {
            var res = parseJson(raw)
            if (!res || res.ok !== true || !res.job_id) return
            var quietId = String(res.job_id)
            var tries = 0
            var poll = function() {
                callModule(Ui.CORE_MODULE, "job", [quietId], function(rawJob) {
                    var job = parseJson(rawJob)
                    if (job && job.ok === true && job.state === "running" && ++tries < 60) {
                        Qt.callLater(function() { quietTimer.restart() })
                        return
                    }
                    refreshCoreStatus(null)
                })
            }
            quietTimer.onFire = poll
            quietTimer.restart()
        })
    }

    function startInstallProver() {
        installingProver = true
        installLine = helperOutdated
            ? "Updating and checking the proving tools…"
            : "Checking the proving tools…"
        callModule(Ui.CORE_MODULE, "start", ["install", JSON.stringify(installArgs(false))], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true && res.job_id) {
                installJobId = String(res.job_id)
                if (stubMode !== "") pollInstallJob()
            } else {
                installingProver = false
                installLine = ColUi.noAnswer(res)
                    ? "Basecamp was too busy to answer. Press the button again."
                    : String(res.error || "Prover download is not configured yet.")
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

    // ── Collections tab actions & verified pixel loader ──────────────────────

    function switchTab(nextTab) {
        activeTab = nextTab === ColUi.TAB_COLLECTIONS ? ColUi.TAB_COLLECTIONS
            : (nextTab === ColUi.TAB_PORTRAITS ? ColUi.TAB_PORTRAITS : ColUi.TAB_PIONEER)
        // A tab press shows the tab itself, never a view left open in it (0.8.1).
        closeCollectionViews()
        // A list that is still loading is new enough.
        if (activeTab === ColUi.TAB_COLLECTIONS && !collectionsLoading) {
            refreshCollections(null)
        }
    }

    // ── Portraits tab (0.8.0) ────────────────────────────────────────────────

    // Draws a set from the seed and count fields (the core draws; nothing is sent or paid).
    // what: "generate" or "shuffle" (the button that says it is working); onDone after a good set.
    function generatePortraits(what, onDone) {
        if (portraitBusy !== "") return
        var sc = PortUi.validateSeed(portraitSeed)
        var cc = PortUi.validateCount(portraitCount)
        portraitHandoffLine = ""
        portraitHandoffError = ""
        if (!sc.ok || !cc.ok) {
            portraitLine = ""
            portraitError = !sc.ok ? sc.error : cc.error
            return
        }
        portraitRun = portraitRun + 1
        var run = portraitRun
        portraitBusy = what === "shuffle" ? "shuffle" : "generate"
        portraitError = ""
        portraitLine = PortUi.generatingLine(cc.count)
        callModule(Ui.CORE_MODULE, "portraits_generate", [sc.clean, String(cc.count)], function(raw) {
            if (run !== portraitRun) return
            portraitBusy = ""
            var res = PortUi.portraitsFromReply(parseJson(raw))
            if (!res.ok) {
                portraitLine = ""
                portraitError = res.error
                return
            }
            portraits = res.list
            portraitSeedShown = res.seed
            portraitLastDraw = res.lastDraw
            portraitBig = -1
            portraitLine = PortUi.generatedLine(res.list.length, res.seed)
            if (onDone) onDone()
        }, 30000)
    }

    // A new random seed, drawn at once.
    function shufflePortraits() {
        if (portraitBusy !== "") return
        portraitSeed = PortUi.randomSeed(Math.random)
        generatePortraits("shuffle", null)
    }

    // Shows portrait i large (again: closes it).
    function openPortrait(i) {
        if (i < 0 || i >= portraits.length) return
        portraitBig = portraitBig === i ? -1 : i
        if (portraitBig >= 0) showPortraitBig()
    }

    function closePortrait() {
        portraitBig = -1
    }

    function showPortraitBig() {
        Qt.callLater(function() {
            if (typeof portraitBigCard === "undefined" || !portraitBigCard || typeof flick === "undefined" || !flick) return
            var y = portraitBigCard.mapToItem(mainCol, 0, 0).y + mainCol.y - root.pageEdge
            flick.contentY = Math.max(0, Math.min(y, flick.contentHeight - flick.height))
        })
    }

    function removePortrait(i) {
        if (portraitBusy !== "" || i < 0 || i >= portraits.length) return
        var left = portraits.length - 1
        portraits = PortUi.removeAt(portraits, i)
        portraitBig = PortUi.bigAfterRemove(portraitBig, i, left)
        portraitError = ""
        portraitHandoffLine = ""
        portraitHandoffError = ""
        portraitLine = left > 0 ? PortUi.removedLine(i + 1, left) : "Removed the last portrait. Press Generate for a new set."
    }

    // Puts a new portrait in place of portrait i: the core's next draw whose mix matches none shown.
    function replacePortrait(i) {
        if (portraitBusy !== "" || i < 0 || i >= portraits.length) return
        portraitRun = portraitRun + 1
        var run = portraitRun
        portraitBusy = "replace"
        portraitError = ""
        portraitHandoffLine = ""
        portraitHandoffError = ""
        portraitLine = "Drawing a new portrait for #" + (i + 1) + "…"
        var args = { after: portraitLastDraw, keep: PortUi.drawsOf(portraits) }
        callModule(Ui.CORE_MODULE, "portraits_replace", [portraitSeedShown, JSON.stringify(args)], function(raw) {
            if (run !== portraitRun) return
            portraitBusy = ""
            var res = parseJson(raw)
            var item = res && res.ok === true ? PortUi.portraitFromReply(res.portrait) : null
            if (item === null) {
                portraitLine = ""
                portraitError = ColUi.replyError(res, "Could not draw a new portrait. Try again.")
                return
            }
            portraits = PortUi.replaceAt(portraits, i, item)
            portraitLastDraw = Math.max(portraitLastDraw, item.draw)
            portraitLine = PortUi.replacedLine(i + 1)
        }, 20000)
    }

    // "Make a collection from these": the core saves the pictures, then the Collections tab's own
    // add form opens with them as one picture per copy. Its approval and payment stay as they are.
    function makeCollectionFromPortraits() {
        if (portraitBusy !== "") return
        portraitHandoffLine = ""
        var blocked = PortUi.handoffBlocked({ count: portraits.length, entered: roomEntered, adding: addBusy, pending: pendingCreate !== null })
        if (blocked !== "") {
            portraitHandoffError = blocked
            return
        }
        portraitRun = portraitRun + 1
        var run = portraitRun
        portraitBusy = "handoff"
        portraitHandoffError = ""
        portraitHandoffLine = "Checking the collection form…"
        refreshCollections(function() {
            if (run !== portraitRun) return
            var again = collectionsError !== "" ? ("Could not check the collections list: " + collectionsError)
                : PortUi.handoffBlocked({ count: portraits.length, entered: roomEntered, adding: addBusy, pending: pendingCreate !== null, listKnown: true, perCopy: perCopyAvailable })
            if (again !== "") {
                portraitBusy = ""
                portraitHandoffLine = ""
                portraitHandoffError = again
                return
            }
            portraitHandoffLine = "Saving the pictures…"
            var draws = PortUi.drawsOf(portraits)
            callModule(Ui.CORE_MODULE, "portraits_save", [portraitSeedShown, JSON.stringify(draws)], function(raw) {
                if (run !== portraitRun) return
                portraitBusy = ""
                var res = parseJson(raw)
                var paths = res && res.ok === true && Array.isArray(res.paths) ? res.paths : []
                if (paths.length !== draws.length) {
                    portraitHandoffLine = ""
                    portraitHandoffError = ColUi.replyError(res, "Could not save the pictures. Try again.")
                    return
                }
                handPortraitsToAddForm(res, paths)
            }, 30000)
        })
    }

    // Fills the Collections tab's add form: name, copies, one picture per copy (checked by the
    // form's own picture check), and the trait counts as a note beside them.
    function handPortraitsToAddForm(res, paths) {
        portraitFormFolder = String(res.folder || "")
        portraitFormNote = ColUi.cleanText(String(res.description || ""), 2000)
        portraitFormCover = portraits.length > 0 ? portraits[0].pixels : null
        addFormOpen = true
        addName = String(res.name || "")
        addCopies = String(paths.length)
        addPictureMode = "files"
        addError = ""
        addLine = ""
        addDoneLine = ""
        addAtForm = false
        activeTab = ColUi.TAB_COLLECTIONS
        checkCollectionPictures(paths)
        portraitHandoffLine = PortUi.handoffDoneLine(paths.length)
        Qt.callLater(function() {
            if (typeof addCard === "undefined" || !addCard || typeof flick === "undefined" || !flick) return
            var y = addCard.mapToItem(mainCol, 0, 0).y + mainCol.y - root.pageEdge
            flick.contentY = Math.max(0, Math.min(y, flick.contentHeight - flick.height))
        })
    }

    function goToEnterStep() {
        activeTab = ColUi.TAB_PIONEER
        inspectStepId = ""
        Qt.callLater(function() {
            if (typeof step3Card !== "undefined" && step3Card) {
                var y = step3Card.mapToItem(mainCol, 0, 0).y + mainCol.y - root.pageEdge
                flick.contentY = Math.max(0, Math.min(y, flick.contentHeight - flick.height))
            }
        })
    }

    function recordCidArt(uri, val) {
        if (!uri || !val || !val.rgba_b64) return
        var bytes = ColUi.base64ToBytes(val.rgba_b64)
        var w = Number(val.width || 0)
        var h = Number(val.height || 0)
        if (w <= 0 || h <= 0 || bytes.length !== w * h * 4) return
        var next = {}
        var ks = Object.keys(cidArtCache || {})
        for (var i = 0; i < ks.length; i++) next[ks[i]] = cidArtCache[ks[i]]
        // isList: the picture came from a one-picture-per-copy list (cid_pixels says so), of
        // listCount pictures (0.8.1: the collection view shows each).
        // anim (0.8.2): an animated picture's frames, checked (else null: the still shows).
        next[uri] = { width: w, height: h, bytes: bytes, isList: !!val.list, piece: val.piece || null,
                      listCount: val.list ? Math.max(0, Math.floor(Number(val.list.count) || 0)) : 0,
                      anim: PicAnim.animFrom(val, uri + "@thumb") }
        cidArtCache = next
    }

    // ── Animated pictures (0.8.2) ──

    // Basecamp's SandboxImages (the only way a picture reaches an Image in its sandbox). In a
    // plain-qml preview (stubMode) a stand-in whose URL is the atlas itself.
    function picSandboxApi() {
        var host = stubMode !== "" ? { sourceFor: function(u) { return u }, release: function(u) {} } : null
        return PicAnim.sandboxApi(host, typeof SandboxImages !== "undefined" ? SandboxImages : null)
    }

    // The atlas URL of an animated picture, held for one more box ("" when Basecamp can't give
    // one: that box keeps showing the still).
    function retainPicAtlas(anim) {
        if (!anim) return ""
        return PicAnim.retain(picAtlasReg, anim.key, function() {
            return PicAnim.sandboxSource(picSandboxApi(), anim.dataUrl, stubMode !== "")
        })
    }

    function releasePicAtlas(anim) {
        if (!anim) return
        PicAnim.release(picAtlasReg, anim.key, function(url) {
            var api = picSandboxApi()
            if (api === null) return
            try {
                api.release(url)
            } catch (e) {
            }
        })
    }

    // Where a picture box is: 2 on screen, 1 near it (within a screen's height), 0 hidden (its
    // tab or view isn't shown) or far. `tick` (picViewTick) makes a binding check again after a
    // scroll; reading the scroll position itself would recheck every box on every pixel.
    function pictureScreenLevel(item, tick) {
        if (!item || !item.visible || item.width <= 0) return 0
        if (typeof flick === "undefined" || !flick) return 2
        var p = item.mapToItem(flick, 0, 0)
        var h = flick.height
        if (p.y + item.height > 0 && p.y < h && p.x + item.width > 0 && p.x < flick.width) return 2
        return p.y + item.height > -h && p.y < 2 * h ? 1 : 0
    }

    function picViewMoved() {
        if (!picViewTimer.running) picViewTimer.start()
    }

    // ── Item and collection views (0.8.1) ──

    function flickY() {
        return typeof flick !== "undefined" && flick ? flick.contentY : 0
    }

    // Scrolls to `y` once the page has its new size (a view shows or hides whole cards: the
    // layout takes a moment to settle).
    function scrollAfterLayout(y) {
        runLater(function() {
            if (typeof flick === "undefined" || !flick) return
            flick.contentY = Math.max(0, Math.min(y, Math.max(0, flick.contentHeight - flick.height)))
        }, 50)
    }

    // A view opens at the top of the Collections tab: when the page was scrolled past it, back to
    // there (its back button in sight); else it stays, the tabs above still in sight.
    function scrollToViewTop() {
        Qt.callLater(function() {
            if (typeof collectionsTabCol === "undefined" || !collectionsTabCol || typeof flick === "undefined" || !flick) return
            var y = collectionsTabCol.mapToItem(mainCol, 0, 0).y + mainCol.y - root.pageEdge
            if (flick.contentY > y) flick.contentY = Math.max(0, y)
        })
    }

    // Opens the item view of the held copy `holding`; `from` "collection" when the open
    // collection view's card was pressed (back returns there), else from Your copies.
    function openCopyView(holding, from) {
        var copy = ColUi.findHeldCopy(heldCopies, holding)
        if (copy === null) return
        var fromView = from === "collection" && colViewShown
        if (fromView) colViewReturnY = flickY()
        else if (colListShown) listReturnY = flickY()
        closeSendCard()
        copyViewHolding = ColUi.stripPrefix(copy.holding)
        copyViewFrom = fromView ? "collection" : "copies"
        if (typeof copyViewDetails !== "undefined" && copyViewDetails) copyViewDetails.open = false
        if (!fromView) colViewConfig = ""
        colBigKey = ""
        colBigUri = ""
        // The big picture (a note picture at its own 384 px, which the item view draws crisp).
        viewBigUri = ColUi.heldCopyPicture(copy)
        viewBigError = ""
        ensureCidBig(viewBigUri)
        ensureDrawn(viewBigUri)
        // Its "Printed in block N" still on its way: asked once now (0.9.0).
        if (ColUi.copyWaitsForBlock(copy)) {
            if (copy.random === true) blockPollSinceMs = Date.now()
            refreshHeldCopies()
        }
        scrollToViewTop()
    }

    // The wallet module on this computer is older than the app: it can't send.
    readonly property bool sendNeedsUpdate: heldCopiesKnown && !coreCanSend

    function openSend() {
        if (copyViewItem === null) return
        sendCard.open(copyViewItem, copyViewOwnPicture || copyViewModel.notePicture)
        showSendCard()
    }

    // Once the page has its new size, as in scrollAfterLayout.
    function showSendCard() {
        runLater(function() {
            if (!sendCard.visible) return
            var y = sendCard.mapToItem(mainCol, 0, 0).y + mainCol.y - root.pageEdge
            flick.contentY = Math.max(0, Math.min(y, flick.contentHeight - flick.height))
        }, 100)
    }

    // Once it has left, its view closes and the result stays in sight; the lists are read again.
    function afterSend(holding, gone) {
        if (gone) {
            var bare = ColUi.stripPrefix(holding)
            heldCopies = heldCopies.filter(function(c) { return !c || ColUi.stripPrefix(c.holding) !== bare })
            if (copyViewHolding === bare) {
                leaveCopyView()
                showSendCard()
            }
        }
        refreshCollections(null)
    }

    function closeCopyView() {
        closeSendCard()
        leaveCopyView()
    }

    // Not while it sends: its result still has to be shown.
    function closeSendCard() {
        if (typeof sendCard !== "undefined" && sendCard) sendCard.close()
    }

    function leaveCopyView() {
        var back = copyViewFrom === "collection" && colViewItem !== null
        copyViewHolding = ""
        copyViewFrom = ""
        viewBigUri = ""
        viewBigError = ""
        if (!back) colViewConfig = ""
        scrollAfterLayout(back ? colViewReturnY : listReturnY)
    }

    // Opens the collection view of the listed collection `config`. A Completion collection asks
    // the referee for its printed copies (only here and on its Refresh).
    function openCollectionView(config) {
        var item = ColUi.findCollection(mergedCollections, config)
        if (item === null) return
        if (colListShown) listReturnY = flickY()
        closeSendCard()
        colViewConfig = item.config
        copyViewHolding = ""
        copyViewFrom = ""
        colViewSort = "score"
        colViewPage = ColUi.COPIES_PAGE
        colBigKey = ""
        colBigUri = ""
        ensureCidThumb(item.uri)
        if (item.finisher && (item.finisher.completion === true || item.finisher.noted === true)) loadColViewCopies()
        loadViewThumbs()
        scrollToViewTop()
    }

    function closeCollectionView() {
        colViewConfig = ""
        copyViewHolding = ""
        copyViewFrom = ""
        viewThumbQueue = []
        scrollAfterLayout(listReturnY)
    }

    // Closes both views at once (a Finisher sheet to show, another tab).
    function closeCollectionViews() {
        closeSendCard()
        copyViewHolding = ""
        copyViewFrom = ""
        colViewConfig = ""
        viewBigUri = ""
        viewBigError = ""
        viewThumbQueue = []
    }

    // The referee's list of the open Completion collection's printed copies (finisher op
    // `copies`). The list shown stays while a new read runs; a reply for another view is kept
    // for that one only.
    function loadColViewCopies() {
        var item = colViewItem
        // A Finisher collection whose copies have rows (0.9.0) has the referee's list too.
        if (item === null || !item.finisher || (item.finisher.completion !== true && item.finisher.noted !== true)) return
        var cfg = item.config
        if (colViewListLoadingFor === cfg) return
        colViewListLoadingFor = cfg
        var game = item.finisher.gameId
        var def = item.definition
        var asked = callModule(Ui.CORE_MODULE, "finisher", ["copies", JSON.stringify({ game_id: game })], function(raw) {
            if (colViewListLoadingFor === cfg) colViewListLoadingFor = ""
            var list = ColUi.printedCopiesFrom(parseJson(raw), game, def)
            list.config = cfg
            colViewList = list
            if (colViewConfig === cfg) loadViewThumbs()
        }, 20000)
        if (!asked) {
            colViewListLoadingFor = ""
            var none = ColUi.printedCopiesFrom(null, game, def)
            none.config = cfg
            colViewList = none
        }
    }

    function setColViewSort(sort) {
        if (ColUi.COPY_SORTS.indexOf(String(sort)) < 0) return
        colViewSort = String(sort)
        loadViewThumbs()
    }

    function showMoreViewCards() {
        colViewPage = colViewPage + ColUi.COPIES_PAGE
        loadViewThumbs()
    }

    // Asks for the shown cards' pictures that aren't loaded, one after another.
    function loadViewThumbs() {
        var cards = colViewCards
        var queue = []
        for (var i = 0; i < cards.length; i++) {
            var u = String(cards[i].picture || "")
            if (u.indexOf("draw://") === 0) ensureDrawn(u)
            if (u.indexOf("cid://") === 0 && !cidArtCache[u] && !cidArtInFlight[u] && queue.indexOf(u) < 0) queue.push(u)
        }
        viewThumbQueue = queue
        if (!viewThumbBusy) nextViewThumb()
    }

    function nextViewThumb() {
        while (viewThumbQueue.length > 0 && (cidArtCache[viewThumbQueue[0]] || cidArtInFlight[viewThumbQueue[0]])) {
            viewThumbQueue = viewThumbQueue.slice(1)
        }
        if (viewThumbQueue.length === 0) {
            viewThumbBusy = false
            return
        }
        var u = viewThumbQueue[0]
        viewThumbQueue = viewThumbQueue.slice(1)
        viewThumbBusy = true
        cidArtInFlight[u] = true
        var asked = callModule(Ui.CORE_MODULE, "cid_pixels", [u, String(ColUi.THUMB_SIDE)], function(raw) {
            cidArtInFlight[u] = false
            var res = parseJson(raw)
            if (res && res.ok === true && res.value) recordCidArt(u, res.value)
            nextViewThumb()
        }, 25000)
        if (!asked) {
            cidArtInFlight[u] = false
            viewThumbQueue = []
            viewThumbBusy = false
        }
    }

    // key = the collection's config (two collections may share one picture).
    function toggleBigArt(key, uri) {
        var k = String(key || "").trim()
        var u = String(uri || "").trim()
        if (k === "" || u === "" || colBigKey === k) {
            colBigKey = ""
            colBigUri = ""
            return
        }
        colBigKey = k
        colBigUri = u
        cidBigError = ""
        ensureCidBig(u)
    }

    function ensureCidBig(uri) {
        var u = String(uri || "").trim()
        if (u === "" || u.indexOf("cid://") !== 0) return
        if (cidBigCache[u] || cidBigInFlight[u]) return
        cidBigInFlight[u] = true
        callModule(Ui.CORE_MODULE, "cid_pixels", [u, String(ColUi.BIG_SIDE)], function(raw) {
            cidBigInFlight[u] = false
            var res = parseJson(raw)
            var val = (res && res.ok === true) ? res.value : null
            var bytes = val ? ColUi.base64ToBytes(val.rgba_b64) : null
            var w = val ? Number(val.width || 0) : 0
            var h = val ? Number(val.height || 0) : 0
            if (!bytes || w <= 0 || h <= 0 || bytes.length !== w * h * 4) {
                if (colBigUri === u) cidBigError = String((res && res.error) || "Could not load the picture.")
                if (viewBigUri === u) viewBigError = ColUi.replyError(res, "Could not load the picture.")
                return
            }
            // Keep only a few big pictures (each is up to 1 MB of pixels).
            var next = {}
            var ks = Object.keys(cidBigCache || {})
            for (var i = Math.max(0, ks.length - 5); i < ks.length; i++) next[ks[i]] = cidBigCache[ks[i]]
            next[u] = { width: w, height: h, bytes: bytes,
                        sourceWidth: Number(val.source_width || w), sourceHeight: Number(val.source_height || h),
                        anim: PicAnim.animFrom(val, u + "@big") }
            cidBigCache = next
        }, 30000)
    }

    // A copy drawn from its prompt (0.10.1): the module that draws it is asked once. Without that
    // module (its app isn't installed) the copy shows its collection's picture.
    function ensureDrawn(uri) {
        var from = ColUi.drawnFrom(uri)
        if (from === null || cidArtCache[uri] || cidArtInFlight[uri]) return
        cidArtInFlight[uri] = true
        var collectionPicture = function() {
            var copy = null
            for (var i = 0; i < heldCopies.length && copy === null; i++) {
                if (ColUi.heldCopyPicture(heldCopies[i]) === uri) copy = heldCopies[i]
            }
            var asked = copy !== null && callModule(Ui.CORE_MODULE, "cid_pixels", [String(copy.uri), String(ColUi.THUMB_SIDE)], function(raw) {
                cidArtInFlight[uri] = false
                var res = parseJson(raw)
                if (res && res.ok === true && res.value) recordCidArt(uri, res.value)
            }, 25000)
            if (!asked) cidArtInFlight[uri] = false
        }
        var asked = callModule(from.module, "draw", [from.prompt], function(raw) {
            var res = parseJson(raw)
            if (typeof res === "string") res = parseJson(res)
            var pixels = ColUi.drawnPixels(res)
            if (pixels === null) {
                collectionPicture()
                return
            }
            cidArtInFlight[uri] = false
            recordCidArt(uri, pixels)
        }, 20000)
        if (!asked) cidArtInFlight[uri] = false
    }

    function ensureCidThumb(uri) {
        var u = String(uri || "").trim()
        if (u.indexOf("draw://") === 0) {
            ensureDrawn(u)
            return
        }
        if (u === "" || u.indexOf("cid://") !== 0) return
        if (cidArtCache && cidArtCache[u]) return
        if (cidArtInFlight && cidArtInFlight[u]) return
        cidArtInFlight[u] = true
        callModule(Ui.CORE_MODULE, "cid_pixels", [u, String(ColUi.THUMB_SIDE)], function(raw) {
            cidArtInFlight[u] = false
            var res = parseJson(raw)
            if (res && res.ok === true && res.value) {
                recordCidArt(u, res.value)
            }
        }, 25000)
    }

    // One at a time: the core answers one call at a time, so a second list would wait behind the
    // first and run out of time. A call while one loads gets a new read once that is in.
    function refreshCollections(onDone) {
        if (collectionsLoading) {
            collectionsWaiting = collectionsWaiting.concat([onDone || null])
            return
        }
        collectionsLoading = true
        collectionsError = ""
        callModule(Ui.CORE_MODULE, "collections_list", [], function(rawList) {
            var listRes = parseJson(rawList)
            if (listRes && listRes.ok === true && Array.isArray(listRes.collections)) {
                collectionsRaw = ColUi.keepUnreachable(collectionsRaw, listRes.collections, listRes.unreachable)
                collectionsNotice = ColUi.unreachableLine(listRes.unreachable)
                perCopyOffer = listRes.per_copy || null
                if (!perCopyAvailable && addPictureMode === "files" && !addBusy) addPictureMode = "file"
            } else {
                // Keep the list already shown; say the refresh failed.
                collectionsNotice = ""
                collectionsError = ColUi.listErrorLine(listRes)
            }
            callModule(Ui.CORE_MODULE, "collections_state", [], function(rawSt) {
                collectionsLoading = false
                collectionsLoaded = true
                var stRes = parseJson(rawSt)
                if (stRes && stRes.ok === true) {
                    takeHeldCopies(stRes)
                    // A copy waits for its print block (0.9.0: after a game claim lands, when
                    // Collections opens, on Refresh): its copies are listed again, quietly, for
                    // up to ColUi.BLOCK_POLL_FOR_MS from this list. The quiet reads never renew it.
                    if (ColUi.anyCopyWaitsForBlock(heldCopies)) blockPollSinceMs = Date.now()
                } else if (collectionsError === "") {
                    collectionsError = "Could not check your copies right now. Press Refresh to try again."
                }
                // The add form's cost line depends on the balance. Asked last: the core answers one
                // call at a time, and a slow status would use up the time the list has.
                var waiting = collectionsWaiting
                if (waiting.length === 0) {
                    checkBalanceNow()
                    refreshFinisherClaims()
                }
                var items = mergedCollections
                for (var i = 0; i < items.length; i++) {
                    ensureCidThumb(items[i].uri)
                    var creatorBare = ColUi.stripPrefix(items[i].creator)
                    if (creatorBare && !lnsNames[creatorBare]) {
                        (function(acct) {
                            lookupLnsReverse(acct, function(nm) {
                                recordLnsName(acct, typeof nm === "string" ? nm.trim() : "")
                            })
                        })(creatorBare)
                    }
                }
                ensureHeldThumbs()
                if (onDone) onDone()
                if (waiting.length > 0) {
                    collectionsWaiting = collectionsWaiting.slice(waiting.length)
                    refreshCollections(function() {
                        for (var k = 0; k < waiting.length; k++) if (waiting[k]) waiting[k]()
                    })
                }
            }, 20000)
        }, 25000)
    }

    // What one collections_state read says: the held copies, a resumable create, and the claims
    // sent but not seen yet.
    function takeHeldCopies(stRes) {
        heldCopies = Array.isArray(stRes.copies) ? stRes.copies : []
        heldCopiesKnown = true
        pendingCreate = stRes.pending_create || null
        colSentClaims = ColUi.sentClaimsFrom(stRes)
        coreCanSend = SendUi.coreCanSend(stRes)
        sentCopies = SendUi.sentLines(stRes.sent_copies)
        if (sentMint && (sentMint.random === true || heldCopies.some(function(c) { return c && c.prompt === sentMint.prompt }))) sentMint = null
        // One that was sent, or may have been, before Logos Pioneers was closed (core 0.8.3).
        if (!sentMint) sentMint = MintUi.newestSent(stRes.sent_prompts)
    }

    function lookForSentMint() {
        if (collectionsLoading || heldCopiesReading) return
        // The core lets the same words be sent again after 10 minutes.
        if (sentMint && Date.now() - sentMint.sentMs > 10 * 60000) { sentMint = null; return }
        refreshHeldCopies()
    }

    function ensureHeldThumbs() {
        for (var j = 0; j < heldCopies.length; j++) {
            ensureCidThumb(ColUi.heldCopyPicture(heldCopies[j]))
        }
    }

    // The held copies alone (one collections_state read, no list read), quietly: a failed read
    // says nothing, and a list on its way reads them anyway.
    function refreshHeldCopies() {
        if (collectionsLoading || heldCopiesReading) return
        heldCopiesReading = true
        var asked = callModule(Ui.CORE_MODULE, "collections_state", [], function(raw) {
            heldCopiesReading = false
            var res = parseJson(raw)
            if (res && res.ok === true) {
                takeHeldCopies(res)
                ensureHeldThumbs()
            }
        }, 20000)
        if (!asked) heldCopiesReading = false
    }

    // One tick of blockPollTimer: a quiet held-copies read while a copy still waits for its
    // block; stopped, with no read, once none does or BLOCK_POLL_FOR_MS has passed. Decided only
    // when no read is on its way.
    function pollHeldBlocks() {
        if (collectionsLoading || heldCopiesReading) return
        if (!ColUi.blockPollDue(heldCopies, blockPollSinceMs, Date.now())) {
            blockPollSinceMs = 0
            return
        }
        refreshHeldCopies()
    }

    function addFormOptions() {
        return {
            name: addName,
            copies: addCopies,
            pictureMode: addPictureMode,
            picturePath: addPicturePath,
            pictureReady: addPictureInfo !== null,
            pictureError: addPictureError,
            pastedCid: addCidInput,
            cidChecking: addCidChecking,
            cidVerified: addCidVerified,
            cidError: addCidError,
            pictureCount: addPictures.length,
            picturesChecking: addPicturesChecking,
            picturesError: addPicturesError,
            picturesReady: addPictures.length > 0 && !addPicturesChecking && addPicturesError === "",
            costShort: addPerCopyCostInfo.short,
            costLine: addPerCopyCostInfo.line
        }
    }

    // One picture per copy: choose several files; copy N gets the Nth by file name.
    function openCollectionPicturesDialog() {
        addPicturesError = ""
        try {
            var dlg = Qt.createQmlObject(
                'import QtQuick.Dialogs; FileDialog { title: "Choose one picture per copy (PNG, JPEG, GIF, or WebP)"; fileMode: FileDialog.OpenFiles; nameFilters: ["Images (*.png *.jpg *.jpeg *.gif *.webp)", "All files (*)"] }',
                root,
                "pioneersColPicsOpen"
            )
            dlg.accepted.connect(function() {
                var picks = []
                var sel = dlg.selectedFiles
                for (var i = 0; i < sel.length; i++) picks.push(String(sel[i]))
                dlg.destroy()
                checkCollectionPictures(ColUi.sortPicturePaths(picks))
            })
            dlg.rejected.connect(function() { dlg.destroy() })
            dlg.open()
        } catch (eDlg) {
            addPicturesError = "The file chooser isn't available here."
        }
    }

    // Checks each chosen picture with the core, one at a time (each at most 256 KiB stored).
    function checkCollectionPictures(paths) {
        var list = Array.isArray(paths) ? paths : []
        addPicturesRun = addPicturesRun + 1
        var run = addPicturesRun
        addPictures = []
        addPicturesPreview = null
        addPicturesError = ""
        if (list.length === 0) {
            addPicturesChecking = false
            addPicturesProgress = ""
            return
        }
        if (list.length > ColUi.MAX_PER_COPY_PICTURES) {
            addPicturesChecking = false
            addPicturesProgress = ""
            addPicturesError = "You chose " + ColUi.formatNumber(list.length) + " pictures; one picture per copy works for up to "
                + ColUi.formatNumber(ColUi.MAX_PER_COPY_PICTURES) + " copies."
            return
        }
        addPicturesChecking = true
        var done = []
        function step(i) {
            if (run !== addPicturesRun) return
            if (i >= list.length) {
                addPictures = done
                addPicturesChecking = false
                addPicturesProgress = ""
                checkBalanceNow()
                return
            }
            addPicturesProgress = "Checking pictures… " + ColUi.formatNumber(i + 1) + " / " + ColUi.formatNumber(list.length)
            var name = ColUi.fileNameOf(list[i])
            callModule(Ui.CORE_MODULE, "prepare_picture", [list[i]], function(raw) {
                if (run !== addPicturesRun) return
                var res = parseJson(raw)
                if (!res || res.ok !== true) {
                    addPicturesChecking = false
                    addPicturesProgress = ""
                    addPicturesError = "Picture " + (i + 1) + " (" + name + "): " + ColUi.replyError(res, "could not be read.")
                    return
                }
                var stored = Number(res.stored_size || res.size || 0)
                if (stored > ColUi.MAX_PER_COPY_STORED_BYTES) {
                    addPicturesChecking = false
                    addPicturesProgress = ""
                    addPicturesError = "Picture " + (i + 1) + " (" + name + ") is " + ColUi.formatNumber(stored)
                        + " bytes stored; with one picture per copy each can be at most 256 KiB."
                    return
                }
                done.push({ path: String(res.path || list[i]), name: name, stored: stored })
                if (i === 0) {
                    var bytes = ColUi.base64ToBytes(res.rgba_b64)
                    var w = Number(res.width || 0)
                    var h = Number(res.height || 0)
                    if (w > 0 && h > 0 && bytes.length === w * h * 4) addPicturesPreview = { width: w, height: h, bytes: bytes }
                }
                step(i + 1)
            }, 30000)
        }
        step(0)
    }

    function openCollectionPictureDialog() {
        addPictureError = ""
        try {
            var dlg = Qt.createQmlObject(
                'import QtQuick.Dialogs; FileDialog { title: "Choose a picture (PNG, JPEG, GIF, or WebP)"; nameFilters: ["Images (*.png *.jpg *.jpeg *.gif *.webp)", "All files (*)"] }',
                root,
                "pioneersColPicOpen"
            )
            dlg.accepted.connect(function() {
                var picked = ColUi.dialogPath(dlg.selectedFile)
                dlg.destroy()
                if (picked !== "") {
                    addPicturePath = picked
                    loadLocalPicturePreview(picked)
                }
            })
            dlg.rejected.connect(function() { dlg.destroy() })
            dlg.open()
        } catch (eDlg) {
            addPictureError = "The file chooser isn't available here. Press Paste cid:// or name, then paste a cid:// address or an LNS name."
        }
    }

    function loadLocalPicturePreview(pathStr) {
        var cleanPath = ColUi.dialogPath(pathStr)
        addPictureRun = addPictureRun + 1
        var run = addPictureRun
        addPicturePath = cleanPath
        addPictureError = ""
        addPictureInfo = null
        addPicturePreview = null
        if (cleanPath === "") return
        callModule(Ui.CORE_MODULE, "prepare_picture", [cleanPath], function(raw) {
            if (run !== addPictureRun) return
            var res = parseJson(raw)
            if (!res || res.ok !== true) {
                addPictureError = ColUi.replyError(res, "Could not read that picture.")
                return
            }
            addPictureInfo = res
            var bytes = ColUi.base64ToBytes(res.rgba_b64)
            var w = Number(res.width || 0)
            var h = Number(res.height || 0)
            if (w > 0 && h > 0 && bytes.length === w * h * 4) {
                addPicturePreview = { width: w, height: h, bytes: bytes }
            }
        }, 20000)
    }

    // The address field changed: what was checked, or is being checked, is no longer in it.
    function cidTextEdited(text) {
        addCidRun = addCidRun + 1
        addCidInput = text
        addCidChecking = false
        addCidVerified = false
        addCidPreview = null
        addCidError = ""
        addCidFromName = ""
    }

    function verifyPastedCid() {
        if (addCidChecking) return
        if (typeof addCidField !== "undefined" && addCidField) {
            addCidInput = String(addCidField.text || "")
        }
        var chk = ColUi.validateCidInput(addCidInput)
        addCidError = ""
        addCidVerified = false
        addCidPreview = null
        addCidFromName = ""
        if (!chk.ok) {
            addCidError = chk.error
            return
        }
        addCidChecking = true
        addCidRun = addCidRun + 1
        var run = addCidRun
        callModule(Ui.CORE_MODULE, "verify_cid", [chk.name ? chk.name : chk.uri], function(raw) {
            if (run !== addCidRun) return
            addCidChecking = false
            var res = parseJson(raw)
            if (!res || res.ok !== true) {
                addCidError = ColUi.replyError(res, "Could not check that picture on chain.")
                return
            }
            // Setting the field text resets the check (onTextChanged), so set the result after it.
            addCidInput = String(res.uri || chk.uri)
            addCidVerified = true
            addCidFromName = res.name ? String(res.name) : ""
            var bytes = ColUi.base64ToBytes(res.rgba_b64)
            var w = Number(res.width || 0)
            var h = Number(res.height || 0)
            if (w > 0 && h > 0 && bytes.length === w * h * 4) {
                addCidPreview = { width: w, height: h, bytes: bytes }
            }
        }, 25000)
    }

    // 0.7.1: a create or claim still running in the core (the app was reopened, or its start
    // reply came too late) shows its progress and result, not "Unfinished" or "Could not start".
    function adoptCollectionJob(job) {
        if (!job || !job.id) return
        if (String(job.state || "") !== "running") {
            settleSeenClaim(job)
            return
        }
        var op = String(job.op || "")
        if (op === "collection_create") {
            if (addBusy && addJobId !== "") return
            addBusy = true
            addJobId = String(job.id)
            addError = ""
            addNotSeenSinceMs = 0
            addLine = String(job.words || ColUi.addStatusLine(job.step, addName, ""))
            if (stubMode !== "") pollCollectionCreateJob()
        } else if (op === "collection_claim") {
            if (colClaimBusy && colClaimJobId !== "") return
            colClaimBusy = true
            colClaimJobId = String(job.id)
            colClaimError = ""
            colClaimRefused = false
            colClaimNotSeenSinceMs = 0
            if (job.result && job.result.config) {
                colClaimConfig = String(job.result.config)
                // So Try again shows if the followed claim then fails.
                for (var ci = 0; ci < mergedCollections.length; ci++) {
                    if (mergedCollections[ci] && String(mergedCollections[ci].config || "") === colClaimConfig) {
                        colClaimLastItem = mergedCollections[ci]
                        if (!job.result.name && mergedCollections[ci].name) colClaimName = String(mergedCollections[ci].name)
                        break
                    }
                }
            }
            if (job.result && job.result.name) colClaimName = String(job.result.name)
            colClaimLine = String(job.words || ColUi.claimStatusLine(job.step, colClaimName, 0, ""))
            if (stubMode !== "") pollCollectionClaimJob()
        }
    }

    // 0.8.0: a claim that was waiting for its block, which this status read just found on chain
    // (status checks its newest waiting job): in a block with no copy, or landed. Said once, in
    // its row (the next status no longer names it), unless a claim is being followed (that one
    // says its own result).
    function settleSeenClaim(job) {
        var st = String(job.state || "")
        if (colClaimBusy || String(job.op || "") !== "collection_claim" || (st !== "failed" && st !== "done")) return
        var cfg = job.result && job.result.config ? String(job.result.config) : ""
        if (cfg === "" || String(job.id) === colSettledJobId) return
        colSettledJobId = String(job.id)
        colClaimConfig = cfg
        colClaimName = String((job.result && job.result.name) || "")
        colClaimLastItem = { config: cfg, name: colClaimName }
        for (var ci = 0; ci < mergedCollections.length; ci++) {
            if (mergedCollections[ci] && ColUi.stripPrefix(mergedCollections[ci].config) === ColUi.stripPrefix(cfg)) {
                colClaimLastItem = mergedCollections[ci]
                if (colClaimName === "") colClaimName = String(mergedCollections[ci].name || "")
                break
            }
        }
        colSentClaims = ColUi.withoutSentClaim(colSentClaims, cfg)
        if (st === "failed") {
            colClaimLine = ""
            colClaimRefused = true
            colClaimError = String(job.error || job.words || "Claim could not be completed.")
        } else {
            colClaimError = ""
            colClaimRefused = false
            colClaimLine = String(job.words || ColUi.claimStatusLine("done", colClaimName, 0, ""))
            refreshCollections(null)
        }
    }

    // A start refused because another collection step runs (`busy_job`): follow that step.
    function adoptBusyJob(res) {
        // No reply (it came too late): the next status names a step that did start.
        if (!res) { refreshCoreStatus(null); return }
        if (!res.busy_job) return
        callModule(Ui.CORE_MODULE, "job", [String(res.busy_job)], function(raw) {
            var job = parseJson(raw)
            if (job && job.ok === true) adoptCollectionJob(job)
        }, 15000)
    }

    // A `start` that timed out was not refused: the core may take it up once it is free. Asks for
    // the job it made: onFound(jobId), or onNone() when the core answers and shows no such job.
    function findLostStart(op, config, onFound, onNone) {
        var sinceMs = Date.now()
        var answers = 0
        function ask() {
            callModule(Ui.CORE_MODULE, "status", [], function(raw) {
                var st = parseJson(raw)
                var jobId = ColUi.lostStartJob(st, op, config)
                if (jobId !== "") {
                    onFound(jobId)
                    return
                }
                if (st && st.ok === true) answers += 1
                if (answers >= 3 || Date.now() - sinceMs > ColUi.LOST_START_LIMIT_MS) onNone()
                else runLater(ask, ColUi.LOST_START_ASK_MS)
            }, 20000)
        }
        ask()
    }

    function followClaimJob(jobId) {
        colClaimJobId = jobId
        if (stubMode !== "") pollCollectionClaimJob()
    }

    // The lost claim has no running job: it finished meanwhile (the copy is held now) or never ran.
    function settleLostClaim() {
        refreshCollections(function() {
            var held = null
            for (var i = 0; i < heldCopies.length; i++) {
                if (heldCopies[i].config === colClaimConfig) held = heldCopies[i]
            }
            colClaimBusy = false
            refreshBalancesAfterFaucet()
            colClaimLine = held ? ColUi.claimStatusLine("done", colClaimName, held.copy_number, "") : ""
            colClaimRefused = held === null
            colClaimError = held ? "" : ColUi.CLAIM_NOT_STARTED_LINE
        })
    }

    function followCreateJob(jobId) {
        addJobId = jobId
        if (stubMode !== "") pollCollectionCreateJob()
    }

    function listedConfigs() {
        var out = {}
        var items = mergedCollections
        for (var i = 0; i < items.length; i++) out[items[i].config] = true
        return out
    }

    // `before`: the collections listed when the button was pressed.
    function followLostCreate(name, before) {
        addLine = ColUi.LOST_CREATE_LINE
        findLostStart("collection_create", "", followCreateJob, function() {
            refreshCollections(function() {
                addBusy = false
                addLine = ""
                refreshBalancesAfterFaucet()
                if (pendingCreate !== null) addError = ColUi.CREATE_UNFINISHED_LINE
                else if (ColUi.newOwnCollection(mergedCollections, name, before)) finishAddForm(ColUi.addStatusLine("done", name, ""))
                else addError = ColUi.CREATE_NOT_STARTED_LINE
            })
        })
    }

    function startCollectionClaim(item) {
        if (!item || !item.config || colClaimBusy || addBusy) return
        // The proving tools aren't ready (0.8.0): nothing starts, an earlier line goes (the list's
        // own line says why, beside Install proving tools), and their state is read again.
        if (ColUi.claimWaitsForProver(item, colProverWaiting, colSentClaims)) {
            colClaimLine = ""
            colClaimError = ""
            colClaimRefused = false
            refreshCoreStatus(null)
            return
        }
        // Without them, a claim of this collection that was already sent is followed: its job is
        // read (the core checks it on chain). Nothing is sent or asked of the faucet.
        if (colProverWaiting) {
            colClaimBusy = true
            colClaimConfig = String(item.config)
            colClaimName = String(item.name || "")
            colClaimError = ""
            colClaimRefused = false
            colClaimLastItem = item
            colClaimNotSeenSinceMs = 0
            colClaimLine = ColUi.SENT_CLAIM_CHECK_LINE
            followClaimJob(ColUi.sentClaimJob(colSentClaims, item.config))
            return
        }
        colClaimBusy = true
        colClaimConfig = String(item.config)
        colClaimName = String(item.name || "")
        colClaimJobId = ""
        colClaimError = ""
        colClaimRefused = false
        colClaimLastItem = item
        colClaimNotSeenSinceMs = 0
        colClaimLine = ColUi.claimStatusLine("faucet", colClaimName, 0, "")
        // Their copy was sent to someone: this press is the second yes (0.11.0).
        var again = colClaimAskConfig !== "" && colClaimAskConfig === colClaimConfig
        colClaimAskConfig = ""
        var argsJson = JSON.stringify(again ? { config: colClaimConfig, again: "true" } : { config: colClaimConfig })
        callModule(Ui.CORE_MODULE, "start", ["collection_claim", argsJson], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true && res.job_id) {
                followClaimJob(String(res.job_id))
            } else if (ColUi.noAnswer(res)) {
                colClaimLine = ColUi.LOST_CLAIM_LINE
                findLostStart("collection_claim", colClaimConfig, followClaimJob, settleLostClaim)
            } else {
                colClaimBusy = false
                colClaimLine = ""
                colClaimRefused = true
                colClaimError = String((res && res.error) || "Could not start the claim.")
                if (res && res.sent_before === true) colClaimAskConfig = colClaimConfig
                adoptBusyJob(res)
                // Refused for want of the proving tools (0.8.0): once their state says so, the
                // list's line and Install button take over from the refusal's words.
                if (res && res.prover_missing === true) {
                    var said = colClaimError
                    refreshCoreStatus(function() {
                        if (colProverWaiting && !colClaimBusy && colClaimError === said) {
                            colClaimError = ""
                            colClaimRefused = false
                        }
                    })
                }
            }
        }, 20000)
    }

    function dismissClaimError() {
        colClaimRefused = false
        colClaimError = ""
        colClaimAskConfig = ""
    }

    function pollCollectionClaimJob() {
        if (!colClaimJobId) return
        callModule(Ui.CORE_MODULE, "job", [colClaimJobId], function(raw) {
            var res = parseJson(raw)
            if (!res || res.ok !== true) return
            var st = String(res.state || "")
            if (st === "running") {
                colClaimNotSeenSinceMs = 0
                colClaimLine = String(res.words || ColUi.claimStatusLine(res.step, colClaimName, 0, ""))
                return
            }
            if (st === "not_seen_yet") {
                if (colClaimNotSeenSinceMs === 0) colClaimNotSeenSinceMs = Date.now()
                // No transaction of it is known (core 0.8.3): it may have gone out or not.
                var maybe = !res.tx && !!res.words
                if (Date.now() - colClaimNotSeenSinceMs < notSeenGiveUpMs) {
                    colClaimLine = maybe ? String(res.words) : "Sent. Waiting for the chain to show it…"
                    return
                }
                colClaimBusy = false
                colClaimJobId = ""
                colClaimNotSeenSinceMs = 0
                colClaimLine = ""
                colClaimRefused = true
                colClaimError = maybe ? String(res.words) : "The claim was sent but the chain hasn't shown it yet. Try again later: it checks this claim first and never sends a second one."
                refreshBalancesAfterFaucet()
                // Without the proving tools (0.8.0): whether its Claim still only follows it (or a
                // new claim, which needs them, is due) is read again.
                if (colProverWaiting) refreshCollections(null)
                return
            }
            colClaimBusy = false
            colClaimJobId = ""
            colClaimNotSeenSinceMs = 0
            refreshBalancesAfterFaucet()
            if (st === "done") {
                var num = (res.result && res.result.copy_number) ? Number(res.result.copy_number) : 0
                colClaimLine = String(res.words || ColUi.claimStatusLine("done", colClaimName, num, ""))
                colClaimError = ""
                colClaimRefused = false
                refreshCollections(null)
            } else {
                colClaimLine = ""
                colClaimRefused = true
                colClaimError = String(res.error || res.words || "Claim could not be completed.")
                // It no longer waits for the chain: a new Claim of it is a new claim (0.8.0).
                colSentClaims = ColUi.withoutSentClaim(colSentClaims, colClaimConfig)
                // Its send failed for want of the proving tools (0.8.0): their state is read again,
                // so Claim waits for them (the Pioneers wallet's balance read above reads it already).
                if (res.result && res.result.prover_missing === true && usingNamesWallet) refreshCoreStatus(null)
            }
        }, 15000)
    }

    function submitAddCollection(atForm) {
        if (addBusy || colClaimBusy) return
        addAtForm = atForm === true
        // One collection at a time: an unfinished one must be finished or discarded first.
        if (pendingCreate !== null) {
            addError = ColUi.PENDING_CREATE_LINE
            return
        }
        // The proving tools aren't ready (0.8.0): nothing starts; the form opens on its line and
        // Install button beside Add collection, and their state is read again.
        if (addProverWaiting) {
            addError = ""
            addFormOpen = true
            refreshCoreStatus(null)
            return
        }
        // Commit text fields before acting.
        if (typeof addNameField !== "undefined" && addNameField) addName = String(addNameField.text || "")
        if (typeof addCopiesField !== "undefined" && addCopiesField) addCopies = String(addCopiesField.text || "")
        if (typeof addCidField !== "undefined" && addCidField) addCidInput = String(addCidField.text || "")
        var chk = ColUi.validateAddForm(addFormOptions())
        if (!chk.ok) {
            addError = chk.error
            return
        }
        addBusy = true
        addError = ""
        addDoneLine = ""
        addJobId = ""
        addNotSeenSinceMs = 0
        addLine = ColUi.addStatusLine("faucet", chk.nameCheck.clean, "")
        var payload = {
            name: chk.nameCheck.clean,
            copies: chk.copiesCheck.copies,
            picture_path: addPictureMode === "file" ? addPicturePath : "",
            pasted_cid: addPictureMode === "cid" ? addCidInput : "",
            resume: false
        }
        if (addPictureMode === "files") {
            var paths = []
            for (var pi = 0; pi < addPictures.length; pi++) paths.push(addPictures[pi].path)
            payload.pictures = paths
        }
        var before = listedConfigs()
        callModule(Ui.CORE_MODULE, "start", ["collection_create", JSON.stringify(payload)], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true && res.job_id) {
                followCreateJob(String(res.job_id))
            } else if (ColUi.noAnswer(res)) {
                followLostCreate(payload.name, before)
            } else {
                addBusy = false
                addLine = ""
                addError = String((res && res.error) || "Could not start adding the collection.")
                adoptBusyJob(res)
                // An unfinished collection the screen didn't know about: load it, so its
                // Resume and Discard show.
                if (res && res.pending_create === true) refreshCollections(null)
                if (res && res.prover_missing === true) addProverRefused()
            }
        }, 20000)
    }

    function startResumeCreate(atForm) {
        if (addBusy || colClaimBusy || !pendingCreate) return
        addAtForm = atForm === true
        // The proving tools aren't ready and it still sends something (0.8.0): nothing starts, an
        // earlier line goes (the unfinished collection's own line says why, beside Install proving
        // tools), and their state is read again.
        if (addProverWaiting) {
            addError = ""
            addLine = ""
            refreshCoreStatus(null)
            return
        }
        discardArmed = false
        addBusy = true
        addError = ""
        addDoneLine = ""
        addJobId = ""
        addNotSeenSinceMs = 0
        addLine = ColUi.addStatusLine(pendingCreate.step, pendingCreate.name, "")
        var name = String(pendingCreate.name || "")
        var before = listedConfigs()
        callModule(Ui.CORE_MODULE, "start", ["collection_create", JSON.stringify({ resume: true })], function(raw) {
            var res = parseJson(raw)
            if (res && res.ok === true && res.job_id) {
                followCreateJob(String(res.job_id))
            } else if (ColUi.noAnswer(res)) {
                followLostCreate(name, before)
            } else {
                addBusy = false
                addLine = ""
                addError = String((res && res.error) || "Could not resume adding the collection.")
                adoptBusyJob(res)
                if (res && res.prover_missing === true) addProverRefused()
            }
        }, 20000)
    }

    // Add or Resume refused for want of the proving tools (0.8.0): their state is read again, and
    // once it says so the card's line and Install button take over from the refusal's words.
    function addProverRefused() {
        var said = addError
        refreshCoreStatus(function() {
            if (addProverWaiting && !addBusy && addError === said) addError = ""
        })
    }

    function discardPendingCreate() {
        if (addBusy || discardBusy) return
        if (!discardArmed) {
            discardArmed = true
            return
        }
        discardBusy = true
        addAtForm = false
        callModule(Ui.CORE_MODULE, "clear_pending_create", [], function(raw) {
            var res = parseJson(raw)
            discardBusy = false
            discardArmed = false
            if (res && res.ok === true) {
                pendingCreate = null
                addError = ""
                addLine = ""
                addDoneLine = "Discarded."
            } else {
                addError = ColUi.replyError(res, "Could not discard it. Try again.")
            }
        }, 15000)
    }

    // The collection is listed: say so and empty the form.
    function finishAddForm(doneLine) {
        // The form closes under the button: bring the line at the top of the card into view, unless
        // the user is looking at something else.
        if (addShownAtForm && activeTab === ColUi.TAB_COLLECTIONS && typeof addCard !== "undefined") {
            var top = addCard.mapToItem(mainCol, 0, 0).y + mainCol.y
            if (top < flick.contentY && top + addCard.height > flick.contentY) flick.contentY = Math.max(0, top - root.pageEdge)
        }
        addLine = ""
        addError = ""
        addDoneLine = doneLine
        addFormOpen = false
        addName = ""
        addCopies = "10"
        addPictureRun = addPictureRun + 1
        addPicturePath = ""
        addPictureInfo = null
        addPicturePreview = null
        addCidInput = ""
        addCidVerified = false
        addCidPreview = null
        addPictures = []
        addPicturesPreview = null
        addPicturesError = ""
    }

    function pollCollectionCreateJob() {
        if (!addJobId) return
        callModule(Ui.CORE_MODULE, "job", [addJobId], function(raw) {
            var res = parseJson(raw)
            if (!res || res.ok !== true) return
            var st = String(res.state || "")
            if (st === "running") {
                addNotSeenSinceMs = 0
                addLine = String(res.words || ColUi.addStatusLine(res.step, addName, ""))
                return
            }
            if (st === "not_seen_yet") {
                if (addNotSeenSinceMs === 0) addNotSeenSinceMs = Date.now()
                if (Date.now() - addNotSeenSinceMs < notSeenGiveUpMs) {
                    addLine = "Sent. Waiting for the chain to show it…"
                    return
                }
                addBusy = false
                addJobId = ""
                addNotSeenSinceMs = 0
                addLine = ""
                addError = "It was sent but the chain hasn't shown it yet. Press Resume later: it checks the chain first and never makes a second collection."
                refreshBalancesAfterFaucet()
                refreshCollections(null)
                return
            }
            addBusy = false
            addJobId = ""
            addNotSeenSinceMs = 0
            refreshBalancesAfterFaucet()
            if (st === "done") {
                finishAddForm(String(res.words || ColUi.addStatusLine("done", addName, "")))
                refreshCollections(null)
            } else {
                addLine = ""
                addError = String(res.error || res.words || "Could not add the collection.")
                refreshCollections(null)
                // A send failed for want of the proving tools (0.8.0): their state is read again,
                // so Resume waits for them (the Pioneers wallet's balance read above reads it already).
                if (res.result && res.result.prover_missing === true && usingNamesWallet) refreshCoreStatus(null)
            }
        }, 15000)
    }

    // One copy in a collection view's grid (0.8.1): its picture, "#N", the character and run (a
    // Completion copy), where it was printed to or whether it is printed yet, and "Yours". One of
    // yours opens its item view.
    component ViewCopyCard: Rectangle {
        id: viewCard
        property var card: null
        readonly property bool opens: card !== null && String(card.holding || "") !== ""
        width: 136
        implicitHeight: viewCardCol.implicitHeight + 16
        radius: 6
        color: viewCardArea.containsMouse && opens ? root.look.raised : root.look.slate
        border.width: 1
        border.color: activeFocus || (card && card.yours) ? root.look.brass : root.look.line
        activeFocusOnTab: opens
        Accessible.role: Accessible.Button
        Accessible.name: card ? String(card.numberLine || "") : ""
        Keys.onReturnPressed: if (opens) root.openCopyView(card.holding, "collection")
        Keys.onSpacePressed: if (opens) root.openCopyView(card.holding, "collection")
        opacity: card && card.printed === false ? 0.7 : 1

        ColumnLayout {
            id: viewCardCol
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 8 }
            spacing: 3

            ColThumbCanvas {
                side: 120
                crop: true
                cornerColor: viewCard.color
                pixels: viewCard.card ? (root.cidArtCache[viewCard.card.picture] || null) : null
                fallbackLabel: !viewCard.card ? "" : viewCard.card.picture === "" && viewCard.card.yours === true ? "?" : viewCard.card.numberLine
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.topMargin: 3
                spacing: 6

                Text {
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                    text: viewCard.card ? viewCard.card.numberLine : ""
                    color: root.look.ink
                    font.family: root.look.sans
                    font.pixelSize: root.look.px(14)
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                }

                Rectangle {
                    visible: viewCard.card !== null && viewCard.card.yours === true
                    radius: 4
                    color: root.look.raised
                    border.width: 1
                    border.color: root.look.brass
                    implicitWidth: viewYoursText.implicitWidth + 10
                    implicitHeight: viewYoursText.implicitHeight + 4

                    Text {
                        id: viewYoursText
                        textFormat: Text.PlainText
                        anchors.centerIn: parent
                        text: "Yours"
                        color: root.look.brass
                        font.family: root.look.sans
                        font.pixelSize: root.look.px(11)
                        font.weight: Font.DemiBold
                    }
                }
            }

            Text {
                textFormat: Text.PlainText
                visible: viewCard.card !== null && viewCard.card.character !== ""
                Layout.fillWidth: true
                text: viewCard.card ? viewCard.card.character : ""
                color: root.look.ink
                font.family: root.look.sans
                font.pixelSize: root.look.px(13)
                wrapMode: Text.Wrap
            }

            // Its traits (0.8.2): "Christmas Village · Hat Red · Outfit Pink", only those it gives.
            Text {
                textFormat: Text.PlainText
                visible: viewCard.card !== null && String(viewCard.card.traitLine || "") !== ""
                Layout.fillWidth: true
                text: viewCard.card ? String(viewCard.card.traitLine || "") : ""
                color: root.look.dim
                font.family: root.look.sans
                font.pixelSize: root.look.px(12)
                wrapMode: Text.Wrap
                // Long traits (up to 48 characters each) end in "…" so one card can't stretch its row.
                maximumLineCount: 2
                elide: Text.ElideRight
            }

            Text {
                textFormat: Text.PlainText
                visible: viewCard.card !== null && viewCard.card.runLine !== ""
                Layout.fillWidth: true
                text: viewCard.card ? viewCard.card.runLine : ""
                color: root.look.dim
                font.family: root.look.sans
                font.pixelSize: root.look.px(12)
                wrapMode: Text.Wrap
            }

            // "Printed to", then the account it was printed to on its own line (an id doesn't wrap well).
            Text {
                textFormat: Text.PlainText
                visible: viewCard.card !== null && viewCard.card.printedTo !== ""
                Layout.fillWidth: true
                text: "Printed to"
                color: root.look.dim
                font.family: root.look.sans
                font.pixelSize: root.look.px(12)
                Accessible.name: viewCard.card ? viewCard.card.printedTo : ""
            }

            Text {
                textFormat: Text.PlainText
                visible: viewCard.card !== null && viewCard.card.account !== ""
                Layout.fillWidth: true
                text: viewCard.card ? viewCard.card.account : ""
                color: root.look.dim
                font.family: root.look.mono
                font.pixelSize: root.look.px(12)
                elide: Text.ElideRight
            }

            Text {
                textFormat: Text.PlainText
                visible: viewCard.card !== null && viewCard.card.status !== ""
                Layout.fillWidth: true
                text: viewCard.card ? viewCard.card.status : ""
                color: viewCard.card && viewCard.card.status === ColUi.UNCHECKED_LINE ? root.look.brass
                    : (viewCard.card && viewCard.card.printed ? root.look.good : root.look.dim)
                font.family: root.look.sans
                font.pixelSize: root.look.px(12)
                wrapMode: Text.Wrap
            }
        }

        MouseArea {
            id: viewCardArea
            anchors.fill: parent
            hoverEnabled: true
            enabled: viewCard.opens
            cursorShape: viewCard.opens ? Qt.PointingHandCursor : Qt.ArrowCursor
            onClicked: root.openCopyView(viewCard.card.holding, "collection")
        }
    }

    // Reusable Canvas renderer for verified RGBA8 collection pictures (no data: URLs).
    // `crisp` (0.8.1, a Completion note's pixel art only): scaled nearest-neighbour by a whole
    // step (1×, 2×… or ½, ⅓…) into an image of the drawn size, which is then drawn unscaled, so
    // every pixel stays sharp. The drawing area is the box less its 2 px margin: a 384 px picture
    // in a 388 px box draws at exactly 384 px. Creators' art keeps the smooth path.
    // 0.8.2: an animated picture (`pixels.anim`) and a small one (128 px a side or less) are pixel
    // art too and drawn the same sharp way (`sharp`). `crop`: the picture fills the square tile to
    // its edges, centred, the overflow cut off, nearest-neighbour at the exact scale (a 40 px
    // picture in a 120 px tile is exactly 3×). `edge`: to the edges, whole, by whole steps (the
    // collection view's 160 px header). An edge-to-edge tile keeps its rounded corners:
    // `cornerColor` (the card behind it) covers the picture's corners. An animated picture moves
    // (AnimFrames) only while its box is on screen and the window shows; until its frames are in,
    // and in a Basecamp without SandboxImages, the still (its first frame) shows.
    component ColThumbCanvas: Rectangle {
        id: thumbBox
        property real side: 72
        property var pixels: null
        property bool crisp: false
        property bool crop: false
        property bool edge: false
        property color cornerColor: root.look.card
        property bool animate: true
        property string fallbackLabel: "Picture"
        readonly property bool showsImage: pixels !== null && Number(pixels.width) > 0 && Number(pixels.height) > 0 && pixels.bytes && pixels.bytes.length === Number(pixels.width) * Number(pixels.height) * 4
        readonly property bool toEdges: crop || edge
        readonly property var anim: animate && showsImage && pixels.anim ? pixels.anim : null
        // A small still is drawn sharp only when it is drawn larger (a smaller box shrinks it smoothly).
        readonly property real drawSide: side - (toEdges ? 0 : 4)
        readonly property bool sharp: crisp || anim !== null || (showsImage && PicAnim.isSmallPicture(pixels.width, pixels.height)
            && drawSide >= (crop ? Math.min(Number(pixels.width), Number(pixels.height)) : Math.max(Number(pixels.width), Number(pixels.height))))
        readonly property int screenLevel: anim !== null ? root.pictureScreenLevel(thumbBox, root.picViewTick) : 0
        // The animation whose atlas this box holds, and its sandbox URL.
        property var heldAnim: null
        property string atlasUrl: ""

        // Holds the atlas while the box is on or near the screen; lets go of it otherwise.
        function syncAtlas() {
            var want = anim !== null && screenLevel > 0 ? anim : null
            if (heldAnim !== null && (want === null || want.key !== heldAnim.key)) {
                var was = heldAnim
                atlasUrl = ""
                heldAnim = null
                root.releasePicAtlas(was)
            }
            if (want !== null && heldAnim === null) {
                var url = root.retainPicAtlas(want)
                if (url !== "") {
                    heldAnim = want
                    atlasUrl = url
                }
            }
        }
        onAnimChanged: syncAtlas()
        onScreenLevelChanged: syncAtlas()
        Component.onCompleted: syncAtlas()
        Component.onDestruction: if (heldAnim !== null) root.releasePicAtlas(heldAnim)

        implicitWidth: side
        implicitHeight: side
        width: side
        height: side
        radius: 6
        color: root.look.slate
        border.width: toEdges ? 0 : 1
        border.color: root.look.line
        clip: true

        Canvas {
            id: thumbCnv
            anchors.fill: parent
            anchors.margins: thumbBox.toEdges ? 0 : 2
            smooth: !thumbBox.sharp
            antialiasing: !thumbBox.sharp
            visible: thumbBox.showsImage && !thumbFrames.ready
            onVisibleChanged: if (visible) requestPaint()
            onWidthChanged: if (visible) requestPaint()
            onHeightChanged: if (visible) requestPaint()
            Connections {
                target: thumbBox
                // Every picture that arrives makes a new cache, so this fires on all cards at once:
                // only the one whose own picture changed paints (0.10.9; 100 copies froze the app).
                function onPixelsChanged() {
                    var bytes = thumbBox.pixels ? thumbBox.pixels.bytes : null
                    if (bytes === thumbCnv.paintedBytes) return
                    thumbCnv.requestPaint()
                }
                function onSharpChanged() { thumbCnv.requestPaint() }
                function onCropChanged() { thumbCnv.requestPaint() }
            }
            property var paintedBytes: null
            property int paints: 0
            onPaint: {
                paints++
                paintedBytes = thumbBox.pixels ? thumbBox.pixels.bytes : null
                var ctx = getContext("2d")
                ctx.reset()
                if (!thumbBox.showsImage) return
                var w = Number(thumbBox.pixels.width)
                var h = Number(thumbBox.pixels.height)
                var bytes = thumbBox.pixels.bytes
                var scale = thumbBox.crop ? Math.max(width / w, height / h) : Math.min(width / w, height / h)
                if (thumbBox.sharp) {
                    // A whole step: k× up, or 1/k down (never below one pixel a side).
                    var step = scale >= 1 ? Math.floor(scale) : 1 / Math.ceil(1 / scale)
                    // A crop fills the tile at its exact scale (still nearest-neighbour).
                    if (thumbBox.crop) step = scale
                    var tw = Math.max(1, Math.floor(w * step + 1e-6))
                    var th = Math.max(1, Math.floor(h * step + 1e-6))
                    // Only the part inside the box is made (a crop's overflow is cut off).
                    var ox = Math.floor((width - tw) / 2)
                    var oy = Math.floor((height - th) / 2)
                    var vx = Math.max(0, -ox)
                    var vy = Math.max(0, -oy)
                    var vw = Math.max(1, Math.min(tw - vx, Math.floor(width)))
                    var vh = Math.max(1, Math.min(th - vy, Math.floor(height)))
                    try {
                        var crispImg = ctx.createImageData(vw, vh)
                        var sd = crispImg.data
                        for (var ty = 0; ty < vh; ty++) {
                            var sy = Math.min(h - 1, Math.floor((ty + vy) / step))
                            for (var tx = 0; tx < vw; tx++) {
                                var si = (sy * w + Math.min(w - 1, Math.floor((tx + vx) / step))) * 4
                                var di = (ty * vw + tx) * 4
                                sd[di] = bytes[si]
                                sd[di + 1] = bytes[si + 1]
                                sd[di + 2] = bytes[si + 2]
                                sd[di + 3] = bytes[si + 3]
                            }
                        }
                        ctx.drawImage(crispImg, Math.max(0, ox), Math.max(0, oy))
                        return
                    } catch (eCrisp) {
                        ctx.reset()
                        // The run loop below at the same step (sharp too).
                        scale = step
                    }
                }
                var left = (width - w * scale) / 2
                var top = (height - h * scale) / 2
                // Fast path: copy the pixels into an image once and let the painter scale it
                // (smooth). The run-by-run fillRect loop below is the fallback.
                if (!thumbBox.sharp) {
                    try {
                        var img = ctx.createImageData(w, h)
                        var d = img.data
                        for (var i = 0; i < bytes.length; i++) d[i] = bytes[i]
                        ctx.drawImage(img, left, top, w * scale, h * scale)
                        return
                    } catch (eFast) {
                        ctx.reset()
                    }
                }
                for (var y = 0; y < h; y++) {
                    var y0 = Math.round(top + y * scale)
                    var y1 = Math.round(top + (y + 1) * scale)
                    var x = 0
                    while (x < w) {
                        var at = (y * w + x) * 4
                        var run = x + 1
                        while (run < w
                            && bytes[at] === bytes[(y * w + run) * 4]
                            && bytes[at + 1] === bytes[(y * w + run) * 4 + 1]
                            && bytes[at + 2] === bytes[(y * w + run) * 4 + 2]
                            && bytes[at + 3] === bytes[(y * w + run) * 4 + 3]) {
                            run++
                        }
                        if (bytes[at + 3] > 0) {
                            ctx.fillStyle = "rgba(" + bytes[at] + "," + bytes[at + 1] + "," + bytes[at + 2] + "," + (bytes[at + 3] / 255) + ")"
                            var x0 = Math.round(left + x * scale)
                            var x1 = Math.round(left + run * scale)
                            ctx.fillRect(x0, y0, Math.max(1, x1 - x0), Math.max(1, y1 - y0))
                        }
                        x = run
                    }
                }
            }
        }

        // An animated picture's frames, one at a time on their own delays (0.8.2).
        AnimFrames {
            id: thumbFrames
            anchors.fill: parent
            anchors.margins: thumbBox.toEdges ? 0 : 2
            anim: thumbBox.heldAnim
            crop: thumbBox.crop
            atlasSource: thumbBox.atlasUrl
            running: thumbBox.screenLevel === 2 && root.picWindowShown
            onPlayingChanged: root.picAnimPlaying = Math.max(0, root.picAnimPlaying + (playing ? 1 : -1))
            Component.onDestruction: if (playing) root.picAnimPlaying = Math.max(0, root.picAnimPlaying - 1)
        }

        // Edge to edge: the card's colour over the picture's corners keeps them round, then the
        // tile's line on top.
        Rectangle {
            visible: thumbBox.toEdges && thumbBox.showsImage
            anchors.fill: parent
            anchors.margins: -4
            radius: thumbBox.radius + 4
            color: "transparent"
            border.width: 4
            border.color: thumbBox.cornerColor
        }

        Rectangle {
            visible: thumbBox.toEdges
            anchors.fill: parent
            radius: thumbBox.radius
            color: "transparent"
            border.width: 1
            border.color: root.look.line
        }

        Text {
            textFormat: Text.PlainText
            visible: !thumbBox.showsImage
            anchors.centerIn: parent
            width: parent.width - 8
            text: thumbBox.fallbackLabel
            color: text === "?" ? root.look.brass : root.look.dim
            font.family: root.look.sans
            font.pixelSize: text === "?" ? Math.round(thumbBox.side * 0.5) : root.look.px(11)
            font.weight: text === "?" ? Font.DemiBold : Font.Normal
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
        }
    }

    // A 24×24 portrait drawn nearest-neighbour: each pixel a `pixel`×`pixel` block, whole canvas
    // pixels only, no smoothing (pixel art stays sharp at any size).
    component PortraitCanvas: Rectangle {
        id: portraitBox
        property int pixel: 3
        property var pixels: null
        property bool selected: false
        readonly property var runs: PortUi.pixelRuns(pixels)
        implicitWidth: pixel * PortUi.GRID + 6
        implicitHeight: pixel * PortUi.GRID + 6
        width: implicitWidth
        height: implicitHeight
        radius: 4
        color: root.look.slate
        border.width: selected ? 3 : 1
        border.color: selected ? root.look.brass : root.look.line

        Canvas {
            id: portraitCnv
            x: 3
            y: 3
            width: portraitBox.pixel * PortUi.GRID
            height: portraitBox.pixel * PortUi.GRID
            antialiasing: false
            smooth: false
            // A tile made with its pixels already set gets no change signal: paint once ready.
            onAvailableChanged: if (available) requestPaint()
            Component.onCompleted: requestPaint()
            onVisibleChanged: if (visible) requestPaint()
            onWidthChanged: requestPaint()
            Connections {
                target: portraitBox
                function onRunsChanged() { portraitCnv.requestPaint() }
            }
            onPaint: {
                var ctx = getContext("2d")
                ctx.reset()
                var r = portraitBox.runs
                var k = portraitBox.pixel
                for (var i = 0; i < r.length; i++) {
                    ctx.fillStyle = r[i].color
                    ctx.fillRect(r[i].x * k, r[i].y * k, r[i].n * k, k)
                }
            }
        }
    }

    Component.onCompleted: startUp()

    // ── Layout (left-aligned shared kit column, never centred) ───────────────

    Rectangle {
        anchors.fill: parent
        color: look.slate
    }

    // While a proof request asks (0.9), the page is held with the sheet at the top of the window,
    // where it fits: its buttons can't scroll out of view.
    Binding {
        target: flick
        property: "contentY"
        value: Math.max(0, proofSheetItem.y + mainCol.y - root.pageEdge)
        when: root.sheetAsking
        restoreMode: Binding.RestoreNone
    }

    Flickable {
        id: flick
        anchors.fill: parent
        // Out of sight, and out of the Tab order, while an NFT claim fills the window (0.10.2).
        visible: mintSheet.request === null
        contentWidth: width
        contentHeight: mainCol.implicitHeight + root.pageEdge * 2
        clip: true
        // Held while a proof request asks (0.9): see the sheet below.
        interactive: !root.sheetAsking
        // Animated pictures check whether they are on screen (0.8.2).
        onContentYChanged: root.picViewMoved()
        onContentHeightChanged: root.picViewMoved()
        onHeightChanged: root.picViewMoved()
        onWidthChanged: root.picViewMoved()

        // Tab goes to a button further down: the page follows it (0.10.6).
        readonly property Item focused: Window.activeFocusItem
        onFocusedChanged: Qt.callLater(followFocus)
        function followFocus() {
            var f = focused
            for (var p = f; p && p !== mainCol; p = p.parent) {}
            if (!f || !p || f.height > height) return
            var top = f.mapToItem(contentItem, 0, 0).y
            if (top >= contentY && top + f.height <= contentY + height) return
            var to = top < contentY ? top - 24 : top + f.height + 24 - height
            contentY = Math.max(0, Math.min(to, contentHeight - height))
        }

        ColumnLayout {
            id: mainCol
            x: root.pageEdge
            y: root.pageEdge
            width: Math.max(224, Math.min(look.pageWidth, flick.width - root.pageEdge * 2))
            spacing: 22

            // 1. Header + top tab bar (left-aligned, never centred, not tiny)
            PageHeader {
                look: root.look
                title: "Logos Pioneers"
                sentence: "Claim a free Logos Pioneers NFT, then enter the room. Posting order is bragging order."
                network: root.networkLabel
                networkDetail: Ui.walletBadgeLine(root.activeWalletModule)
            }

            // Another app's membership proof request (0.9): above every tab, first thing seen.
            // While it asks, the page is held at its top and it fits the window, so Approve and
            // Not now are always in view; its facts scroll inside it.
            ProofRequestSheet {
                id: proofSheetItem
                look: root.look
                maxHeight: flick.height - root.pageEdge * 2
                model: root.proofSheet
                phase: root.sheetPhase
                line: root.sheetLine
                lineTone: root.sheetLineTone
                detail: root.sheetDetail
                moreLine: Ui.proofSheetMoreLine(root.sheetMore)
                goneLine: root.sheetGoneLine
                backLine: root.sheetBackLine
                topupShown: root.topupOfferedNow && (root.sheetPhase !== "failed" || root.sheetFailCode === "FEE_RESERVE")
                topupRules: Ui.topupRulesLine(root.topupInfo)
                topupBusy: root.topupBusy
                topupLine: root.sheetPhase !== "" && root.sheetPhase !== "gone" ? root.topupLine : ""
                topupTone: root.topupTone
                installBusy: root.installingProver
                installLine: root.installLine
                onApprove: root.approveAppRequest()
                onDecline: root.declineAppRequest()
                onBack: root.backToRequester()
                onTopup: root.requestTopup()
                onInstall: root.startInstallProver()
                onClose: root.closeProofSheet()
            }

            // Wraps onto a second line in a narrow window (three tabs, never squeezed or centred).
            Flow {
                id: topTabBar
                Layout.fillWidth: true
                spacing: 10

                Rectangle {
                    id: tabPioneerBtn
                    readonly property bool isActive: root.activeTab === ColUi.TAB_PIONEER
                    implicitWidth: tabPioneerText.implicitWidth + 28
                    implicitHeight: 40
                    width: implicitWidth
                    height: implicitHeight
                    radius: 6
                    color: isActive ? look.brass : (tabPioneerArea.containsMouse ? look.raised : look.card)
                    border.width: activeFocus ? 2 : (isActive ? 0 : 1)
                    border.color: activeFocus ? (isActive ? look.ink : look.brass) : look.line
                    activeFocusOnTab: true
                    Accessible.role: Accessible.PageTab
                    Accessible.name: "Your Pioneer"
                    Keys.onReturnPressed: root.switchTab(ColUi.TAB_PIONEER)
                    Keys.onSpacePressed: root.switchTab(ColUi.TAB_PIONEER)

                    Text {
                        id: tabPioneerText
                        textFormat: Text.PlainText
                        anchors.centerIn: parent
                        text: "Your Pioneer"
                        color: tabPioneerBtn.isActive ? look.slate : look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(16)
                        font.weight: Font.DemiBold
                    }

                    MouseArea {
                        id: tabPioneerArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.switchTab(ColUi.TAB_PIONEER)
                    }
                }

                Rectangle {
                    id: tabCollectionsBtn
                    readonly property bool isActive: root.activeTab === ColUi.TAB_COLLECTIONS
                    implicitWidth: tabCollectionsText.implicitWidth + 28
                    implicitHeight: 40
                    width: implicitWidth
                    height: implicitHeight
                    radius: 6
                    color: isActive ? look.brass : (tabCollectionsArea.containsMouse ? look.raised : look.card)
                    border.width: activeFocus ? 2 : (isActive ? 0 : 1)
                    border.color: activeFocus ? (isActive ? look.ink : look.brass) : look.line
                    activeFocusOnTab: true
                    Accessible.role: Accessible.PageTab
                    Accessible.name: "Collections"
                    Keys.onReturnPressed: root.switchTab(ColUi.TAB_COLLECTIONS)
                    Keys.onSpacePressed: root.switchTab(ColUi.TAB_COLLECTIONS)

                    Text {
                        id: tabCollectionsText
                        textFormat: Text.PlainText
                        anchors.centerIn: parent
                        text: "Collections"
                        color: tabCollectionsBtn.isActive ? look.slate : look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(16)
                        font.weight: Font.DemiBold
                    }

                    MouseArea {
                        id: tabCollectionsArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.switchTab(ColUi.TAB_COLLECTIONS)
                    }
                }

                Rectangle {
                    id: tabPortraitsBtn
                    readonly property bool isActive: root.activeTab === ColUi.TAB_PORTRAITS
                    implicitWidth: tabPortraitsText.implicitWidth + 28
                    implicitHeight: 40
                    width: implicitWidth
                    height: implicitHeight
                    radius: 6
                    color: isActive ? look.brass : (tabPortraitsArea.containsMouse ? look.raised : look.card)
                    border.width: activeFocus ? 2 : (isActive ? 0 : 1)
                    border.color: activeFocus ? (isActive ? look.ink : look.brass) : look.line
                    activeFocusOnTab: true
                    Accessible.role: Accessible.PageTab
                    Accessible.name: "Portraits"
                    Keys.onReturnPressed: root.switchTab(ColUi.TAB_PORTRAITS)
                    Keys.onSpacePressed: root.switchTab(ColUi.TAB_PORTRAITS)

                    Text {
                        id: tabPortraitsText
                        textFormat: Text.PlainText
                        anchors.centerIn: parent
                        text: "Portraits"
                        color: tabPortraitsBtn.isActive ? look.slate : look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(16)
                        font.weight: Font.DemiBold
                    }

                    MouseArea {
                        id: tabPortraitsArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.switchTab(ColUi.TAB_PORTRAITS)
                    }
                }
            }

            // ── Collections tab body ─────────────────────────────────────────
            ColumnLayout {
                id: collectionsTabCol
                visible: root.activeTab === ColUi.TAB_COLLECTIONS
                Layout.fillWidth: true
                spacing: 18

                // Finisher NFT sheet: LNS Browser asked to claim a game's Finisher NFT
                // (`lez.game.finish`). One sheet: the account, the cost, Claim or Cancel.
                Rectangle {
                    id: finSheetCard
                    visible: root.finIntent !== null
                    readonly property bool done: root.finIntent !== null && root.finIntent.done === true
                    readonly property string problem: root.finIntent !== null ? String(root.finIntent.problem || "") : ""
                    readonly property bool showsCost: root.finSheet !== null && !done && problem === ""
                    // Its own claim's line (0.7.2: never another game's).
                    readonly property string line: root.finIntent !== null ? String(root.finIntent.line || "") : ""
                    readonly property string lineTone: root.finIntent !== null ? String(root.finIntent.lineTone || "") : ""
                    Layout.fillWidth: true
                    implicitHeight: finSheetCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.brass

                    ColumnLayout {
                        id: finSheetCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 10

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            // The referee's name for the game (from the core's reply), never the asking app's words.
                            text: root.finSheet !== null ? root.finSheet.title : FinUi.checkingTitle(root.finIntent !== null ? root.finIntent.title : "")
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        // Why this NFT (0.8.1): a run with Continue earns the Finisher NFT, not the Completion one.
                        Text {
                            textFormat: Text.PlainText
                            visible: finSheetCard.showsCost && root.finSheet.reasonLine !== ""
                            Layout.fillWidth: true
                            text: root.finSheet !== null ? root.finSheet.reasonLine : ""
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: FinUi.askedByLine(root.finIntent !== null ? root.finIntent.requester : "")
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.finQuoting || root.finAnswerWaiting
                            Layout.fillWidth: true
                            text: FinUi.CHECKING_LINE
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: finSheetCard.problem !== ""
                            Layout.fillWidth: true
                            text: finSheetCard.problem
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        // The account that pays: the main Pioneers account, ticked.
                        RowLayout {
                            visible: finSheetCard.showsCost
                            Layout.fillWidth: true
                            spacing: 10

                            Rectangle {
                                implicitWidth: 20
                                implicitHeight: 20
                                radius: 4
                                color: look.raised
                                border.width: 1
                                border.color: look.brass
                                Accessible.role: Accessible.CheckBox
                                Accessible.name: "Pay from the main Pioneers account"

                                Text {
                                    textFormat: Text.PlainText
                                    anchors.centerIn: parent
                                    text: "✓"
                                    color: look.brass
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    font.weight: Font.DemiBold
                                }
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: root.finSheet !== null ? root.finSheet.accountLine : ""
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }
                        }

                        Repeater {
                            model: finSheetCard.showsCost ? root.finSheet.lines : []
                            delegate: FactRow {
                                required property var modelData
                                look: root.look
                                key: modelData.label
                                value: modelData.value
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: finSheetCard.showsCost && root.finSheet.description !== ""
                            Layout.fillWidth: true
                            text: root.finSheet !== null ? root.finSheet.description : ""
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: finSheetCard.showsCost
                            Layout.fillWidth: true
                            text: (root.finSheet !== null ? root.finSheet.noteLine : FinUi.SHEET_NOTE_LINE) + " " + FinUi.SHEET_WHERE_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: finSheetCard.showsCost && root.finSheet.shortLine !== ""
                            Layout.fillWidth: true
                            text: root.finSheet !== null ? root.finSheet.shortLine : ""
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        // Wraps on narrow windows (390 px with Get test LEZ and Check again).
                        Flow {
                            visible: finSheetCard.showsCost
                            Layout.fillWidth: true
                            spacing: 10

                            Action {
                                look: root.look
                                strong: true
                                label: finSheetCard.lineTone === "bad" ? "Try again" : "Claim"
                                busyLabel: "Claiming…"
                                working: root.finClaimBusy
                                enabledNow: !root.finClaimBusy && !root.finQuoting && root.finSheet !== null && !root.finSheet.needsMore
                                onPressed: root.approveFinisher()
                            }
                            Action {
                                look: root.look
                                visible: root.finSheet !== null && root.finSheet.needsMore
                                label: "Get test LEZ"
                                busyLabel: "Asking…"
                                working: root.finFaucetBusy
                                enabledNow: !root.finFaucetBusy && !root.finClaimBusy
                                onPressed: root.finisherFaucet()
                            }
                            Action {
                                look: root.look
                                visible: root.finSheet !== null && root.finSheet.needsMore
                                label: "Check again"
                                busyLabel: "Checking…"
                                working: root.finQuoting
                                enabledNow: !root.finQuoting && !root.finClaimBusy
                                onPressed: root.quoteFinisher()
                            }
                            Link {
                                look: root.look
                                visible: !root.finClaimBusy
                                height: 38
                                verticalAlignment: Text.AlignVCenter
                                text: "Cancel"
                                onPressed: root.cancelFinisher()
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.finFaucetLine !== "" && finSheetCard.showsCost
                            Layout.fillWidth: true
                            text: root.finFaucetLine
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: finSheetCard.line !== ""
                            Layout.fillWidth: true
                            text: finSheetCard.line
                            color: finSheetCard.lineTone === "good" ? look.good : (finSheetCard.lineTone === "bad" ? look.brass : look.ink)
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        // Answered ok: false after it showed a price: this request can't claim any more.
                        Text {
                            textFormat: Text.PlainText
                            visible: finSheetCard.done && root.finIntent !== null && root.finIntent.answeredOk === false
                                && root.finIntent.quote !== null && root.finIntent.quote !== undefined
                            Layout.fillWidth: true
                            text: FinUi.ENDED_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        Link {
                            look: root.look
                            visible: !root.finClaimBusy && !root.finQuoting && !root.finAnswerWaiting && !finSheetCard.showsCost
                            text: "Close"
                            onPressed: root.closeFinisherSheet()
                        }
                    }
                }

                // ── Item view (0.8.1): one held copy, big ──
                Rectangle {
                    id: copyViewCard
                    visible: root.copyViewShown
                    Layout.fillWidth: true
                    implicitHeight: copyViewCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: copyViewCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12
                        readonly property var view: root.copyViewModel
                        readonly property var big: view ? (root.cidBigCache[view.picture] || null) : null
                        // Small pixel art (an animated picture, or 128 px a side or less): the largest
                        // whole multiple that fits, up to 480 px (0.8.2: a 40 px picture is 12×, 8× narrow).
                        readonly property int artSide: PicAnim.wholeMultipleSide(big || (view ? (root.cidArtCache[view.picture] || null) : null),
                            Math.min(ColUi.BIG_VIEW_MAX, width - 4))
                        // A note picture is pixel art: 384 px, or 192 when narrow, by whole steps.
                        readonly property int pictureSide: artSide > 0 ? artSide + 4
                            : view && view.notePicture
                            ? ColUi.notePictureSide(width - 4) + 4
                            : Math.max(96, Math.min(ColUi.BIG_VIEW_MAX, width))

                        BackButton {
                            look: root.look
                            label: root.copyViewFrom === "collection" && root.colViewItem !== null ? root.colViewItem.name : "Your copies"
                            onPressed: root.closeCopyView()
                        }

                        ColThumbCanvas {
                            side: copyViewCol.pictureSide
                            // The big picture once it is here (until then the small one, smooth).
                            pixels: copyViewCol.big || (copyViewCol.view ? (root.cidArtCache[copyViewCol.view.picture] || null) : null)
                            crisp: copyViewCol.view !== null && copyViewCol.view.notePicture && copyViewCol.big !== null
                            fallbackLabel: copyViewCol.view !== null && copyViewCol.view.drawing ? "?" : root.viewBigError !== "" ? "Could not load" : "Loading…"
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.viewBigError !== "" && copyViewCol.big === null
                            Layout.fillWidth: true
                            text: root.viewBigError
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: copyViewCol.view ? copyViewCol.view.title : ""
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(20)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        // A Completion copy's run, from its note: Character, Score, Time, Lives lost.
                        ColumnLayout {
                            visible: copyViewCol.view !== null && copyViewCol.view.values.length > 0
                            Layout.fillWidth: true
                            spacing: 6
                            Repeater {
                                model: copyViewCol.view ? copyViewCol.view.values : []
                                delegate: FactRow {
                                    required property var modelData
                                    look: root.look
                                    key: modelData.label
                                    value: modelData.value
                                }
                            }
                        }

                        // A copy of a random collection that isn't drawn yet (0.12.0).
                        Text {
                            textFormat: Text.PlainText
                            visible: copyViewCol.view !== null && copyViewCol.view.drawing && text !== ColUi.READING_LINE
                            Layout.fillWidth: true
                            text: copyViewCol.view ? copyViewCol.view.waitLine : ""
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        // A game NFT's rows (0.9.0) are followed by the block it was printed in.
                        Text {
                            textFormat: Text.PlainText
                            visible: copyViewCol.view !== null && copyViewCol.view.hasRows && copyViewCol.view.blockLine !== ""
                            Layout.fillWidth: true
                            text: copyViewCol.view ? copyViewCol.view.blockLine : ""
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        // What it is for: a game's Finisher or Completion NFT.
                        Text {
                            textFormat: Text.PlainText
                            readonly property string kindLine: FinUi.copyKindLine(root.copyViewCollection ? root.copyViewCollection.finisher : null)
                            visible: kindLine !== ""
                            Layout.fillWidth: true
                            text: kindLine
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.copyViewOwnPicture
                            Layout.fillWidth: true
                            text: ColUi.OWN_PICTURE_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: copyViewCol.view !== null && copyViewCol.view.unchecked
                            Layout.fillWidth: true
                            text: ColUi.UNCHECKED_LINE
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            visible: copyViewCol.view !== null && copyViewCol.view.unchecked
                            label: "Refresh"
                            busyLabel: "Checking…"
                            working: root.collectionsLoading
                            onPressed: root.refreshCollections(null)
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.copyViewItem !== null && !!root.copyViewItem.sending && !sendCard.opened
                            Layout.fillWidth: true
                            text: visible ? String(root.copyViewItem.sending.message || "") : ""
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        // Its picture as a file, and sharing it (0.12.1).
                        PieceShare {
                            look: root.look
                            host: root
                            coreModule: Ui.CORE_MODULE
                            piece: copyViewCol.view === null || copyViewCol.view.unchecked ? null
                                : ShareUi.shareOf(root.copyViewItem, copyViewCol.view.title, root.copyViewCopies)
                            waiting: copyViewCol.view !== null && !copyViewCol.view.unchecked && copyViewCol.view.waitLine === ColUi.READING_LINE ? ColUi.READING_LINE : ""
                            onOutdated: { root.blockPollSinceMs = Date.now(); root.refreshHeldCopies() }
                            Layout.fillWidth: true
                        }

                        Action {
                            look: root.look
                            visible: root.copyViewItem !== null && !root.copyViewItem.sending && !copyViewCol.view.unchecked && !sendCard.opened && !root.sendNeedsUpdate
                            label: "Send"
                            onPressed: root.openSend()
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.sendNeedsUpdate
                            Layout.fillWidth: true
                            text: SendUi.UPDATE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }
                    }
                }

                // Sending it (0.11.0). Stays with its result once the copy has left.
                SendCard {
                    id: sendCard
                    look: root.look
                    host: root
                    coreModule: Ui.CORE_MODULE
                    copiedFor: root.copyFeedbackFor
                    nftProgram: root.nftProgram
                    onMoved: (holding, gone) => root.afterSend(holding, gone)
                    onPaid: root.refreshActiveWalletBalances()
                }

                // The item view's ids, folded (0.8.1): its holding, its collection, its run record.
                TechDetails {
                    id: copyViewDetails
                    visible: root.copyViewShown
                    look: root.look
                    title: "Details"
                    // A copy with rows (0.9.0) says its block under the rows already.
                    summary: root.copyViewModel && root.copyViewModel.blockLine !== "" && !root.copyViewModel.hasRows ? root.copyViewModel.blockLine : "Holding and collection"

                    RowLayout {
                        visible: root.copyViewModel !== null && root.copyViewModel.holding !== ""
                        Layout.fillWidth: true
                        spacing: 10
                        FactRow {
                            look: root.look
                            key: "Holding"
                            value: root.copyViewModel ? root.copyViewModel.holding : ""
                            monospace: true
                        }
                        Link {
                            look: root.look
                            Layout.alignment: Qt.AlignTop
                            text: root.copyFeedbackFor === "view-holding" ? "Copied." : "Copy"
                            onPressed: root.copyToClipboard(root.copyViewModel ? root.copyViewModel.holding : "", "view-holding")
                        }
                    }

                    RowLayout {
                        visible: root.copyViewModel !== null && root.copyViewModel.definition !== ""
                        Layout.fillWidth: true
                        spacing: 10
                        FactRow {
                            look: root.look
                            key: "Collection"
                            value: root.copyViewModel ? root.copyViewModel.definition : ""
                            monospace: true
                        }
                        Link {
                            look: root.look
                            Layout.alignment: Qt.AlignTop
                            text: root.copyFeedbackFor === "view-collection" ? "Copied." : "Copy"
                            onPressed: root.copyToClipboard(root.copyViewModel ? root.copyViewModel.definition : "", "view-collection")
                        }
                    }

                    // The replay the referee checked (a Completion copy's note says where it is stored).
                    RowLayout {
                        visible: root.copyViewModel !== null && root.copyViewModel.replay !== ""
                        Layout.fillWidth: true
                        spacing: 10
                        FactRow {
                            look: root.look
                            key: "Run record"
                            value: root.copyViewModel ? root.copyViewModel.replay : ""
                            monospace: true
                        }
                        Link {
                            look: root.look
                            Layout.alignment: Qt.AlignTop
                            text: root.copyFeedbackFor === "view-replay" ? "Copied." : "Copy"
                            onPressed: root.copyToClipboard(root.copyViewModel ? root.copyViewModel.replay : "", "view-replay")
                        }
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.copyViewModel !== null && root.copyViewModel.blockLine !== ""
                        Layout.fillWidth: true
                        text: root.copyViewModel ? root.copyViewModel.blockLine : ""
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }
                }

                // ── Collection view (0.8.1): one listed collection and its copies ──
                Rectangle {
                    id: colViewCard
                    visible: root.colViewShown
                    Layout.fillWidth: true
                    implicitHeight: colViewHeadCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: colViewHeadCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12
                        readonly property var item: root.colViewItem
                        // The claim's progress and result, beside its Claim (as in its list row).
                        readonly property string viewClaimNote: item === null || root.colClaimConfig !== item.config ? ""
                            : (root.colClaimError !== "" ? root.colClaimError
                                // A landed claim's "You hold copy #N of …" would repeat the line above it.
                                : (!root.colClaimBusy && root.colViewHeld.length > 0 ? "" : root.colClaimLine))
                        readonly property string viewBusyLabel: root.colClaimLine === ColUi.LOST_CLAIM_LINE
                            || (item !== null && root.colClaimJobId !== "" && root.colClaimJobId === ColUi.sentClaimJob(root.colSentClaims, item.config)) ? "Checking…" : "Claiming…"

                        BackButton {
                            look: root.look
                            label: "Collections"
                            onPressed: root.closeCollectionView()
                        }

                        GridLayout {
                            readonly property bool narrow: colViewHeadCol.width < 480
                            Layout.fillWidth: true
                            columns: narrow ? 1 : 2
                            columnSpacing: 16
                            rowSpacing: 12

                            ColThumbCanvas {
                                Layout.alignment: Qt.AlignTop
                                side: 160
                                edge: true
                                cornerColor: colViewCard.color
                                pixels: colViewHeadCol.item ? (root.cidArtCache[colViewHeadCol.item.uri] || null) : null
                                fallbackLabel: "Art"
                            }

                            ColumnLayout {
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignTop
                                spacing: 6

                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: colViewHeadCol.item ? colViewHeadCol.item.name : ""
                                    color: look.ink
                                    font.family: look.sans
                                    font.pixelSize: look.px(20)
                                    font.weight: Font.DemiBold
                                    wrapMode: Text.Wrap
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: colViewHeadCol.item ? "by " + ColUi.formatCreator(colViewHeadCol.item.creator, root.lnsNames) : ""
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    visible: colViewHeadCol.item !== null && colViewHeadCol.item.description !== ""
                                    Layout.fillWidth: true
                                    text: colViewHeadCol.item ? colViewHeadCol.item.description : ""
                                    color: look.ink
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }

                                // How to earn one (a minter's collection has no Claim).
                                Text {
                                    textFormat: Text.PlainText
                                    visible: colViewHeadCol.item !== null && colViewHeadCol.item.minter !== ""
                                    Layout.fillWidth: true
                                    Layout.topMargin: 4
                                    text: FinUi.earnLine(colViewHeadCol.item ? colViewHeadCol.item.finisher : null)
                                    color: look.ink
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    font.weight: Font.DemiBold
                                    wrapMode: Text.Wrap
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: colViewHeadCol.item ? colViewHeadCol.item.copiesLine + (root.colViewKind === "percopy" ? " · one picture per copy" : "") : ""
                                    color: colViewHeadCol.item && colViewHeadCol.item.soldOut ? look.brass : look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: ColUi.holdsLine(root.colViewHeld)
                                    color: root.colViewHeld.length > 0 ? look.good : look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    font.weight: root.colViewHeld.length > 0 ? Font.DemiBold : Font.Normal
                                    wrapMode: Text.Wrap
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    visible: colViewHeadCol.viewClaimNote !== ""
                                    Layout.fillWidth: true
                                    Layout.topMargin: 4
                                    text: colViewHeadCol.viewClaimNote
                                    color: root.colClaimError !== "" ? look.brass : (root.colClaimBusy ? look.ink : look.good)
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    font.weight: Font.DemiBold
                                    wrapMode: Text.Wrap
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    visible: root.roomEntered && colViewHeadCol.item !== null && ColUi.showsClaim(colViewHeadCol.item, root.heldCopiesKnown)
                                        && ColUi.claimWaitsForProver(colViewHeadCol.item, root.colProverWaiting, root.colSentClaims)
                                    Layout.fillWidth: true
                                    text: ColUi.proverWaitLine("claim", root.proverInstallConfigured, root.helperOutdated)
                                    color: look.brass
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }

                                Flow {
                                    Layout.fillWidth: true
                                    Layout.topMargin: 4
                                    spacing: 10
                                    visible: root.roomEntered && colViewHeadCol.item !== null && ColUi.showsClaim(colViewHeadCol.item, root.heldCopiesKnown)

                                    Action {
                                        look: root.look
                                        label: colViewHeadCol.item !== null && root.colClaimAskConfig === colViewHeadCol.item.config ? "Claim again" : "Claim"
                                        busyLabel: colViewHeadCol.viewBusyLabel
                                        working: root.colClaimBusy && colViewHeadCol.item !== null && root.colClaimConfig === colViewHeadCol.item.config
                                        enabledNow: !root.colClaimBusy && !root.addBusy && !ColUi.claimWaitsForProver(colViewHeadCol.item, root.colProverWaiting, root.colSentClaims)
                                        onPressed: root.startCollectionClaim(colViewHeadCol.item)
                                    }

                                    Action {
                                        look: root.look
                                        visible: ColUi.claimWaitsForProver(colViewHeadCol.item, root.colProverWaiting, root.colSentClaims) && root.proverInstallConfigured
                                        label: root.helperOutdated ? "Update proving tools" : "Install proving tools"
                                        busyLabel: root.helperOutdated ? "Updating…" : "Installing…"
                                        working: root.installingProver
                                        changes: true
                                        busy: root.anyBusy
                                        onPressed: root.startInstallProver()
                                    }
                                }
                            }
                        }
                    }
                }

                // The collection view's copies: the referee's list (a Completion collection), every
                // copy's own picture (one picture per copy), or your copies.
                Rectangle {
                    id: colViewCopiesCard
                    visible: root.colViewShown
                    Layout.fillWidth: true
                    implicitHeight: colViewCopiesCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: colViewCopiesCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12
                        readonly property bool completion: root.colViewKind === "completion"
                        readonly property bool loading: completion && root.colViewItem !== null && root.colViewListLoadingFor === root.colViewItem.config
                        readonly property var list: root.colViewListHere

                        // Refresh goes under the title in a narrow window.
                        GridLayout {
                            id: colViewHead
                            readonly property bool narrow: width < 320
                            Layout.fillWidth: true
                            columns: narrow ? 3 : 4
                            columnSpacing: 10
                            rowSpacing: 10

                            Text {
                                textFormat: Text.PlainText
                                // A Completion collection whose list couldn't be read shows only your copies (colViewTotal counts them).
                                text: root.colViewKind === "other" || (root.colViewKind === "completion" && !root.colViewListOk) ? "Your copies"
                                    : (root.colViewKind === "percopy" ? "Copies" : "Printed copies")
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(18)
                                font.weight: Font.DemiBold
                            }

                            Text {
                                textFormat: Text.PlainText
                                text: root.colViewTotal > 0 ? "(" + ColUi.formatNumber(root.colViewTotal) + ")" : ""
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(15)
                            }

                            Item { Layout.fillWidth: true }

                            Action {
                                look: root.look
                                visible: colViewCopiesCol.completion
                                Layout.columnSpan: colViewHead.narrow ? 3 : 1
                                label: "Refresh"
                                busyLabel: "Checking…"
                                working: colViewCopiesCol.loading
                                onPressed: root.loadColViewCopies()
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: colViewCopiesCol.completion && root.colViewListOk
                            Layout.fillWidth: true
                            text: ColUi.REFEREE_LIST_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: colViewCopiesCol.loading && colViewCopiesCol.list === null
                            Layout.fillWidth: true
                            text: ColUi.COPIES_LOADING_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: colViewCopiesCol.completion && colViewCopiesCol.list !== null && colViewCopiesCol.list.state === "none"
                            Layout.fillWidth: true
                            text: ColUi.COPIES_NONE_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        // The full list couldn't be read: your own copies show, and Refresh asks again.
                        Text {
                            textFormat: Text.PlainText
                            visible: colViewCopiesCol.completion && colViewCopiesCol.list !== null && colViewCopiesCol.list.state === "failed"
                            Layout.fillWidth: true
                            text: ColUi.COPIES_FAILED_LINE
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            readonly property string line: colViewCopiesCol.completion && root.colViewListOk ? ColUi.droppedLine(colViewCopiesCol.list.dropped) : ""
                            visible: line !== ""
                            Layout.fillWidth: true
                            text: line
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        // Completion: the order of the referee's list.
                        Flow {
                            visible: colViewCopiesCol.completion && root.colViewListOk && colViewCopiesCol.list.copies.length > 1
                            Layout.fillWidth: true
                            spacing: 10

                            Text {
                                textFormat: Text.PlainText
                                height: look.px(36)
                                verticalAlignment: Text.AlignVCenter
                                text: "Sort by"
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                            }

                            Repeater {
                                model: ColUi.copySortsFor(root.colViewListHere ? root.colViewListHere.copies : [])
                                delegate: Action {
                                    required property var modelData
                                    look: root.look
                                    label: ColUi.COPY_SORT_LABELS[modelData]
                                    strong: ColUi.shownSort(root.colViewSort, root.colViewListHere ? root.colViewListHere.copies : []) === modelData
                                    onPressed: root.setColViewSort(modelData)
                                }
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.colViewCards.length === 0 && !colViewCopiesCol.loading
                            Layout.fillWidth: true
                            text: ColUi.COPIES_NONE_HELD_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Flow {
                            Layout.fillWidth: true
                            spacing: 12

                            Repeater {
                                model: root.colViewCards
                                delegate: ViewCopyCard {
                                    required property var modelData
                                    card: modelData
                                }
                            }
                        }

                        Link {
                            look: root.look
                            readonly property string line: ColUi.showMoreLine(root.colViewCards.length, root.colViewTotal)
                            visible: line !== "" && root.colViewKind !== "other"
                            text: line
                            onPressed: root.showMoreViewCards()
                        }
                    }
                }

                // Non-entrant notice (read-only list below); not under a Finisher sheet, which needs no room entry
                Rectangle {
                    visible: root.colListShown && !root.roomEntered && root.finIntent === null
                    Layout.fillWidth: true
                    implicitHeight: notEnteredCol.implicitHeight + 24
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.brass

                    ColumnLayout {
                        id: notEnteredCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                        spacing: 10

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: ColUi.NOT_ENTERED_LINE
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            strong: true
                            label: "Enter the room"
                            onPressed: root.goToEnterStep()
                        }
                    }
                }

                // Faucet refusal banner with Try again
                Rectangle {
                    visible: root.colClaimRefused && root.colClaimError !== "" && !root.colClaimInList
                    Layout.fillWidth: true
                    implicitHeight: faucetRefusedCol.implicitHeight + 24
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.brass

                    ColumnLayout {
                        id: faucetRefusedCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
                        spacing: 10

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: root.colClaimError
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            wrapMode: Text.Wrap
                        }

                        RowLayout {
                            spacing: 10
                            Action {
                                look: root.look
                                visible: root.colClaimLastItem !== null
                                label: root.colClaimAskConfig !== "" ? "Claim again" : "Try again"
                                // Off while the proving tools aren't ready, unless its claim was
                                // already sent (0.8.0): then it follows that claim.
                                enabledNow: !root.colClaimBusy && !root.addBusy && !root.colClaimRetryWaits
                                onPressed: root.startCollectionClaim(root.colClaimLastItem)
                            }
                            Link {
                                look: root.look
                                text: "Dismiss"
                                onPressed: root.dismissClaimError()
                            }
                        }

                        // Try again waits for the proving tools (0.8.0): they install here when the
                        // list below doesn't offer them.
                        Text {
                            textFormat: Text.PlainText
                            visible: root.claimBannerProverShown
                            Layout.fillWidth: true
                            text: ColUi.proverWaitLine("claim", root.proverInstallConfigured, root.helperOutdated, "Try again")
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            visible: root.claimBannerProverShown && root.proverInstallConfigured && !root.helperOutdated
                            label: "Install proving tools"
                            busyLabel: "Installing…"
                            working: root.installingProver
                            changes: true
                            busy: root.anyBusy
                            onPressed: root.startInstallProver()
                        }

                        Action {
                            look: root.look
                            visible: root.claimBannerProverShown && root.proverInstallConfigured && root.helperOutdated
                            label: "Update proving tools"
                            busyLabel: "Updating…"
                            working: root.installingProver
                            changes: true
                            busy: root.anyBusy
                            onPressed: root.startInstallProver()
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.claimBannerProverShown && root.installLine !== ""
                            Layout.fillWidth: true
                            text: root.installLine
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }
                    }
                }

                // Claim progress or confirmation line
                Rectangle {
                    visible: root.colClaimLine !== "" && !root.colClaimInList
                    Layout.fillWidth: true
                    implicitHeight: claimBannerText.implicitHeight + 20
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: root.colClaimBusy ? look.brass : look.good

                    Text {
                        id: claimBannerText
                        textFormat: Text.PlainText
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
                        text: root.colClaimLine
                        color: look.ink
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        font.weight: Font.DemiBold
                        wrapMode: Text.Wrap
                    }
                }

                // Your copies (verified on chain)
                Rectangle {
                    // Anyone holding copies (a Finisher NFT needs no room entry).
                    visible: root.colListShown && (root.heldCopies.length > 0 || root.sentMint !== null || root.sentCopies.length > 0)
                    Layout.fillWidth: true
                    implicitHeight: copiesCardCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: copiesCardCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12

                        Text {
                            textFormat: Text.PlainText
                            text: "Your copies"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.DemiBold
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.sentMint !== null
                            Layout.fillWidth: true
                            text: !root.sentMint ? "" : "“" + root.sentMint.prompt + (root.sentMint.maybe ? "” may still be on its way. It shows here once it is in a block." : "” was sent and isn't in a block yet. It shows here once it is.")
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        // A grid of picture cards (0.8.1): wraps to two a row in a narrow window. A card
                        // opens the copy's item view.
                        Flow {
                            visible: root.heldCopies.length > 0
                            Layout.fillWidth: true
                            spacing: 12

                            Repeater {
                                model: root.heldCopies
                                delegate: Rectangle {
                                    id: heldCard
                                    required property var modelData
                                    // A per-copy collection shows this copy's own picture (uri#N); a Completion
                                    // copy the picture on its note (0.8.1).
                                    readonly property string picUri: ColUi.heldCopyPicture(modelData)
                                    readonly property string gameLine: ColUi.completionShortLine(modelData)
                                    readonly property string traitLine: ColUi.completionTraitLine(modelData)
                                    width: 136
                                    implicitHeight: heldCardCol.implicitHeight + 16
                                    radius: 6
                                    color: heldCardArea.containsMouse ? look.raised : look.slate
                                    border.width: 1
                                    border.color: heldCardArea.containsMouse || activeFocus ? look.brass : look.line
                                    activeFocusOnTab: true
                                    Accessible.role: Accessible.Button
                                    Accessible.name: modelData.random === true ? ColUi.copyTitle(modelData) : String(modelData.name || "NFT") + " #" + String(modelData.copy_number || "")
                                    Keys.onReturnPressed: root.openCopyView(heldCard.modelData.holding, "copies")
                                    Keys.onSpacePressed: root.openCopyView(heldCard.modelData.holding, "copies")

                                    ColumnLayout {
                                        id: heldCardCol
                                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 8 }
                                        spacing: 3

                                        ColThumbCanvas {
                                            side: 120
                                            crop: true
                                            cornerColor: heldCard.color
                                            pixels: root.cidArtCache[heldCard.picUri] || null
                                            fallbackLabel: ColUi.waitsForDraw(modelData) ? "?" : modelData.random !== true && Number(modelData.copy_number || 0) > 0 ? "#" + String(modelData.copy_number) : "NFT"
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            Layout.fillWidth: true
                                            Layout.topMargin: 3
                                            text: ColUi.copyTitle(modelData)
                                            color: look.ink
                                            font.family: look.sans
                                            font.pixelSize: look.px(14)
                                            font.weight: Font.DemiBold
                                            wrapMode: Text.Wrap
                                        }

                                        // Its traits (0.8.2), only those it gives; two lines at most.
                                        Text {
                                            textFormat: Text.PlainText
                                            visible: heldCard.traitLine !== ""
                                            Layout.fillWidth: true
                                            text: heldCard.traitLine
                                            color: look.dim
                                            font.family: look.sans
                                            font.pixelSize: look.px(12)
                                            wrapMode: Text.Wrap
                                            maximumLineCount: 2
                                            elide: Text.ElideRight
                                        }

                                        // A Completion copy's run (0.8.1): score and time, under the copy's
                                        // name; its item view has the character and lives lost too.
                                        Text {
                                            textFormat: Text.PlainText
                                            visible: heldCard.gameLine !== ""
                                            Layout.fillWidth: true
                                            text: heldCard.gameLine
                                            color: look.dim
                                            font.family: look.sans
                                            font.pixelSize: look.px(12)
                                            wrapMode: Text.Wrap
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            visible: !!modelData.sending
                                            Layout.fillWidth: true
                                            text: "Being sent"
                                            color: look.brass
                                            font.family: look.sans
                                            font.pixelSize: look.px(12)
                                            wrapMode: Text.Wrap
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            visible: modelData.unchecked === true
                                            Layout.fillWidth: true
                                            text: ColUi.UNCHECKED_LINE
                                            color: look.brass
                                            font.family: look.sans
                                            font.pixelSize: look.px(12)
                                            wrapMode: Text.Wrap
                                        }
                                    }

                                    MouseArea {
                                        id: heldCardArea
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        Accessible.role: Accessible.Button
                                        Accessible.name: "Open " + ColUi.copyTitle(heldCard.modelData)
                                        onClicked: root.openCopyView(heldCard.modelData.holding, "copies")
                                    }
                                }
                            }
                        }

                        // What left for another wallet, newest first.
                        Repeater {
                            model: root.sentCopies.slice(0, root.sentCopiesShown)
                            delegate: RowLayout {
                                id: sentRow
                                required property var modelData
                                Layout.fillWidth: true
                                spacing: 10
                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: sentRow.modelData.line
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }
                                Link {
                                    look: root.look
                                    Layout.alignment: Qt.AlignTop
                                    text: root.copyFeedbackFor === "sent-" + sentRow.modelData.holding ? "Copied." : "Copy account"
                                    onPressed: root.copyToClipboard(sentRow.modelData.to, "sent-" + sentRow.modelData.holding)
                                }
                            }
                        }
                        Link {
                            look: root.look
                            visible: root.sentCopies.length > root.sentCopiesShown
                            text: "Show all " + root.sentCopies.length + " sent"
                            onPressed: root.sentCopiesShown = root.sentCopies.length
                        }
                    }
                }

                // Your Finisher claims: how each run you sent from LNS Browser ended, with Try again.
                Rectangle {
                    // Only the claims still to follow or retry: a landed one is in Your copies (0.8.1).
                    visible: root.colListShown && root.finClaimsShown.length > 0
                    Layout.fillWidth: true
                    implicitHeight: finClaimsCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: finClaimsCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12

                        Text {
                            textFormat: Text.PlainText
                            text: FinUi.claimsHeading(root.finClaimsShown)
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.DemiBold
                        }

                        Repeater {
                            model: root.finClaimsShown
                            delegate: ColumnLayout {
                                id: finClaimRow
                                required property var modelData
                                readonly property var row: FinUi.claimRow(modelData)
                                readonly property bool mine: root.finJobGame !== "" && root.finJobGame === row.gameId
                                readonly property bool showsRunLine: root.finRowShowsRunLine(row)
                                Layout.fillWidth: true
                                spacing: 4

                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: finClaimRow.row.title
                                    color: look.ink
                                    font.family: look.sans
                                    font.pixelSize: look.px(15)
                                    font.weight: Font.DemiBold
                                    wrapMode: Text.Wrap
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: finClaimRow.showsRunLine ? root.finLine : finClaimRow.row.line
                                    color: finClaimRow.showsRunLine && root.finLineTone === "bad" ? look.brass
                                        : (finClaimRow.row.tone === "good" ? look.good : (finClaimRow.row.tone === "pending" ? look.brass : look.dim))
                                    font.family: look.sans
                                    font.pixelSize: look.px(13)
                                    wrapMode: Text.Wrap
                                }

                                Link {
                                    look: root.look
                                    visible: finClaimRow.row.onItsWay && (!root.finWatching(finClaimRow.row.gameId) || finClaimRow.row.unreachable)
                                    text: root.finCheckingGame === finClaimRow.row.gameId ? "Checking…" : "Check now"
                                    onPressed: root.checkFinisherNow(finClaimRow.row.gameId)
                                }

                                Action {
                                    look: root.look
                                    visible: finClaimRow.row.canRetry
                                    label: "Try again"
                                    busyLabel: "Trying again…"
                                    working: root.finClaimBusy && finClaimRow.mine
                                    enabledNow: !root.finClaimBusy
                                    onPressed: root.retryFinisherClaim(finClaimRow.row.gameId)
                                }
                            }
                        }
                    }
                }

                // Add a collection (room entrants only)
                Rectangle {
                    id: addCard
                    visible: root.colListShown && root.roomEntered
                    Layout.fillWidth: true
                    implicitHeight: addCardCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: addCardCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12

                        GridLayout {
                            Layout.fillWidth: true
                            columns: width < 380 ? 1 : 2
                            columnSpacing: 10
                            rowSpacing: 10

                            Text {
                                textFormat: Text.PlainText
                                text: "Add a collection"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(18)
                                font.weight: Font.DemiBold
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                            }

                            Action {
                                look: root.look
                                visible: !root.addBusy
                                label: root.addFormOpen ? "Hide form" : "Add a collection"
                                strong: !root.addFormOpen && root.pendingCreate === null
                                // Off while an unfinished collection waits (Resume or Discard it).
                                enabledNow: !root.colClaimBusy && (root.addFormOpen || root.pendingCreate === null)
                                onPressed: root.addFormOpen = !root.addFormOpen
                            }
                        }

                        // Resumable create banner
                        Rectangle {
                            visible: root.pendingCreate !== null && !root.addBusy
                            Layout.fillWidth: true
                            implicitHeight: resumeCol.implicitHeight + 20
                            radius: 6
                            color: look.raised
                            border.width: 1
                            border.color: look.brass

                            ColumnLayout {
                                id: resumeCol
                                anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
                                spacing: 8

                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: ColUi.resumeCreateSummary(root.pendingCreate)
                                    color: look.ink
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }

                                GridLayout {
                                    columns: resumeCol.width < 330 ? 1 : 2
                                    columnSpacing: 10
                                    rowSpacing: 10
                                    Action {
                                        look: root.look
                                        strong: true
                                        label: "Resume"
                                        // Off while it still sends something and the proving tools aren't ready (0.8.0).
                                        enabledNow: !root.colClaimBusy && !root.addBusy && !root.discardBusy && !root.addProverWaiting
                                        onPressed: root.startResumeCreate()
                                    }
                                    Link {
                                        look: root.look
                                        text: root.discardBusy ? "Discarding…" : (root.discardArmed ? "Press again to discard" : "Discard")
                                        onPressed: root.discardPendingCreate()
                                    }
                                }

                                // The proving tools aren't ready (0.8.0): Resume waits, and they install here.
                                Text {
                                    textFormat: Text.PlainText
                                    visible: root.addProverWaiting
                                    Layout.fillWidth: true
                                    text: ColUi.proverWaitLine("resume", root.proverInstallConfigured, root.helperOutdated)
                                    color: look.brass
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }

                                Action {
                                    look: root.look
                                    visible: root.addProverWaiting && root.proverInstallConfigured && !root.helperOutdated
                                    label: "Install proving tools"
                                    busyLabel: "Installing…"
                                    working: root.installingProver
                                    changes: true
                                    busy: root.anyBusy
                                    onPressed: root.startInstallProver()
                                }

                                Action {
                                    look: root.look
                                    visible: root.addProverWaiting && root.proverInstallConfigured && root.helperOutdated
                                    label: "Update proving tools"
                                    busyLabel: "Updating…"
                                    working: root.installingProver
                                    changes: true
                                    busy: root.anyBusy
                                    onPressed: root.startInstallProver()
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    visible: root.addProverWaiting && root.installLine !== ""
                                    Layout.fillWidth: true
                                    text: root.installLine
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    visible: root.discardArmed
                                    Layout.fillWidth: true
                                    text: ColUi.DISCARD_WARNING_LINE
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(13)
                                    wrapMode: Text.Wrap
                                }
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.addLine !== "" && !root.addShownAtForm
                            Layout.fillWidth: true
                            text: root.addLine
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.addDoneLine !== ""
                            Layout.fillWidth: true
                            text: root.addDoneLine
                            color: look.good
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        RowLayout {
                            visible: root.addError !== "" && !root.addShownAtForm
                            Layout.fillWidth: true
                            spacing: 10

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: root.addError
                                color: look.brass
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }

                            Action {
                                look: root.look
                                visible: !root.addBusy
                                label: "Try again"
                                // Off while the proving tools aren't ready (0.8.0): the line below,
                                // the form or the unfinished collection's box offers them.
                                enabledNow: !root.colClaimBusy && !root.addProverWaiting
                                onPressed: {
                                    if (root.pendingCreate !== null) root.startResumeCreate()
                                    else root.submitAddCollection()
                                }
                            }
                        }

                        // The form is closed (0.8.0): the proving tools install here, under Try again.
                        Text {
                            textFormat: Text.PlainText
                            visible: root.addErrorProverShown
                            Layout.fillWidth: true
                            text: ColUi.proverWaitLine("add", root.proverInstallConfigured, root.helperOutdated, "Try again")
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            visible: root.addErrorProverShown && root.proverInstallConfigured && !root.helperOutdated
                            label: "Install proving tools"
                            busyLabel: "Installing…"
                            working: root.installingProver
                            changes: true
                            busy: root.anyBusy
                            onPressed: root.startInstallProver()
                        }

                        Action {
                            look: root.look
                            visible: root.addErrorProverShown && root.proverInstallConfigured && root.helperOutdated
                            label: "Update proving tools"
                            busyLabel: "Updating…"
                            working: root.installingProver
                            changes: true
                            busy: root.anyBusy
                            onPressed: root.startInstallProver()
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.addErrorProverShown && root.installLine !== ""
                            Layout.fillWidth: true
                            text: root.installLine
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        ColumnLayout {
                            visible: root.addFormOpen || root.addBusy
                            Layout.fillWidth: true
                            spacing: 12

                            // Collection name + live UTF-8 byte counter
                            RowLayout {
                                Layout.fillWidth: true
                                Text {
                                    textFormat: Text.PlainText
                                    text: "Collection name"
                                    color: look.ink
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    font.weight: Font.DemiBold
                                    Layout.fillWidth: true
                                }
                                Text {
                                    textFormat: Text.PlainText
                                    text: String(root.addNameCheck.bytes) + " / " + String(ColUi.MAX_NAME_BYTES) + " bytes"
                                    color: root.addNameCheck.bytes > ColUi.MAX_NAME_BYTES ? look.brass : look.dim
                                    font.family: look.mono
                                    font.pixelSize: look.px(12)
                                }
                            }

                            Field {
                                id: addNameField
                                look: root.look
                                Layout.fillWidth: true
                                hint: "e.g. Orbit Postcards"
                                text: root.addName
                                onTextChanged: root.addName = text
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.addName !== "" && !root.addNameCheck.ok
                                Layout.fillWidth: true
                                text: root.addNameCheck.error
                                color: look.brass
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                wrapMode: Text.Wrap
                            }

                            // Picture: pick local file or paste cid://
                            Text {
                                textFormat: Text.PlainText
                                text: root.addPictureMode === "cid" ? "Picture (a cid:// already stored with ChunkTech, or an LNS name with a cid record: PNG, JPEG, GIF, or WebP)"
                                    : (root.addPictureMode === "files" ? "One picture per copy (PNG, JPEG, GIF, or WebP · one file per copy, at most 256 KiB stored each · copy 1 gets the first file by name, copy 2 the next, and so on)"
                                    : "Picture (PNG, JPEG, GIF, or WebP · a file to upload: max 1 MiB stored, 2048 px a side)")
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                font.weight: Font.DemiBold
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                            }

                            // Wraps on narrow windows (three choices with one picture per copy).
                            Flow {
                                Layout.fillWidth: true
                                spacing: 10
                                Action {
                                    look: root.look
                                    label: "Choose picture file"
                                    strong: root.addPictureMode === "file"
                                    enabledNow: !root.addBusy
                                    onPressed: { root.addPictureMode = "file"; root.openCollectionPictureDialog() }
                                }
                                Action {
                                    look: root.look
                                    label: "Paste cid:// or name"
                                    strong: root.addPictureMode === "cid"
                                    enabledNow: !root.addBusy
                                    onPressed: root.addPictureMode = "cid"
                                }
                                Action {
                                    visible: root.perCopyAvailable
                                    look: root.look
                                    label: "Choose one picture per copy"
                                    width: Math.min(implicitWidth, parent.width)
                                    busyLabel: "Checking…"
                                    working: root.addPicturesChecking
                                    strong: root.addPictureMode === "files"
                                    enabledNow: !root.addBusy
                                    onPressed: { root.addPictureMode = "files"; root.openCollectionPicturesDialog() }
                                }
                            }

                            // One picture per copy: the cover (copy 1), the count and the check progress.
                            RowLayout {
                                visible: root.addPictureMode === "files" && (root.addPictures.length > 0 || root.addPicturesChecking)
                                Layout.fillWidth: true
                                spacing: 12

                                ColThumbCanvas {
                                    visible: !(root.portraitNoteShown && root.portraitFormCover !== null)
                                    side: 84
                                    pixels: root.addPicturesPreview
                                    fallbackLabel: "Copy 1"
                                }

                                // Pictures from Portraits: their cover, sharp.
                                PortraitCanvas {
                                    visible: root.portraitNoteShown && root.portraitFormCover !== null
                                    pixel: 3
                                    pixels: root.portraitFormCover
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 4
                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        text: root.addPicturesChecking
                                            ? root.addPicturesProgress
                                            : (ColUi.formatNumber(root.addPictures.length) + " pictures, one per copy")
                                        color: look.ink
                                        font.family: look.sans
                                        font.pixelSize: look.px(14)
                                        font.weight: Font.DemiBold
                                        wrapMode: Text.Wrap
                                    }
                                    Text {
                                        textFormat: Text.PlainText
                                        visible: !root.addPicturesChecking && root.addPictures.length > 0
                                        Layout.fillWidth: true
                                        text: root.addPictures.length > 0
                                            ? ("Copy 1: " + root.addPictures[0].name + (root.addPictures.length > 1 ? " … copy " + ColUi.formatNumber(root.addPictures.length) + ": " + root.addPictures[root.addPictures.length - 1].name : "") + " · the first picture is the cover")
                                            : ""
                                        color: look.dim
                                        font.family: look.mono
                                        font.pixelSize: look.px(13)
                                        wrapMode: Text.Wrap
                                    }
                                }
                            }

                            // The pictures came from the Portraits tab: their trait counts.
                            Rectangle {
                                id: portraitNoteBox
                                visible: root.portraitNoteShown
                                Layout.fillWidth: true
                                implicitHeight: portraitNoteCol.implicitHeight + 20
                                radius: 6
                                color: look.raised
                                border.width: 1
                                border.color: look.line

                                ColumnLayout {
                                    id: portraitNoteCol
                                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
                                    spacing: 6

                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        text: "From Portraits"
                                        color: look.ink
                                        font.family: look.sans
                                        font.pixelSize: look.px(14)
                                        font.weight: Font.DemiBold
                                    }
                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        text: root.portraitFormNote
                                        color: look.ink
                                        font.family: look.sans
                                        font.pixelSize: look.px(13)
                                        wrapMode: Text.Wrap
                                    }
                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        text: PortUi.NOTE_STAYS_LINE
                                        color: look.dim
                                        font.family: look.sans
                                        font.pixelSize: look.px(12)
                                        wrapMode: Text.Wrap
                                    }
                                    Link {
                                        look: root.look
                                        text: "Back to Portraits"
                                        onPressed: root.switchTab(ColUi.TAB_PORTRAITS)
                                    }
                                }
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.addPictureMode === "files" && root.addPicturesError !== ""
                                Layout.fillWidth: true
                                text: root.addPicturesError
                                color: look.brass
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                wrapMode: Text.Wrap
                            }

                            // File picker summary + preview
                            RowLayout {
                                visible: root.addPictureMode === "file" && (root.addPicturePath !== "" || root.addPicturePreview !== null)
                                Layout.fillWidth: true
                                spacing: 12

                                ColThumbCanvas {
                                    side: 84
                                    pixels: root.addPicturePreview
                                    fallbackLabel: "Preview"
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: 4
                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        text: root.addPictureInfo ? String(root.addPictureInfo.filename || root.addPicturePath) : root.addPicturePath
                                        color: look.ink
                                        font.family: look.mono
                                        font.pixelSize: look.px(13)
                                        wrapMode: Text.Wrap
                                    }
                                    Text {
                                        textFormat: Text.PlainText
                                        visible: root.addPictureInfo !== null
                                        Layout.fillWidth: true
                                        text: root.addPictureInfo
                                            ? (String(root.addPictureInfo.source_width || "") + "×" + String(root.addPictureInfo.source_height || "") + " px · " + ColUi.formatNumber(root.addPictureInfo.stored_size || root.addPictureInfo.size || 0) + " bytes stored")
                                            : ""
                                        color: look.dim
                                        font.family: look.sans
                                        font.pixelSize: look.px(13)
                                        wrapMode: Text.Wrap
                                    }
                                }
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.addPictureMode === "file" && root.addPictureError !== ""
                                Layout.fillWidth: true
                                text: root.addPictureError
                                color: look.brass
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                wrapMode: Text.Wrap
                            }

                            // Paste cid:// input + verify button + preview
                            ColumnLayout {
                                visible: root.addPictureMode === "cid"
                                Layout.fillWidth: true
                                spacing: 8

                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 10
                                    Field {
                                        id: addCidField
                                        look: root.look
                                        Layout.fillWidth: true
                                        code: true
                                        hint: "a cid:// or an LNS name"
                                        text: root.addCidInput
                                        onTextChanged: root.cidTextEdited(text)
                                        onAccepted: root.verifyPastedCid()
                                    }
                                    Action {
                                        look: root.look
                                        label: "Check picture"
                                        busyLabel: "Checking…"
                                        working: root.addCidChecking
                                        enabledNow: !root.addBusy
                                        onPressed: root.verifyPastedCid()
                                    }
                                }

                                RowLayout {
                                    visible: root.addCidVerified && root.addCidPreview !== null
                                    spacing: 12
                                    ColThumbCanvas {
                                        side: 84
                                        pixels: root.addCidPreview
                                        fallbackLabel: "CID"
                                    }
                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        wrapMode: Text.WrapAnywhere
                                        text: root.addCidFromName !== ""
                                            ? root.addCidFromName + " → " + ColUi.cleanText(root.addCidInput, 80) + "\nVerified on chain and ready to use."
                                            : "Verified on chain and ready to use."
                                        color: look.good
                                        font.family: look.sans
                                        font.pixelSize: look.px(13)
                                    }
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    visible: root.addCidError !== ""
                                    Layout.fillWidth: true
                                    text: root.addCidError
                                    color: look.brass
                                    font.family: look.sans
                                    font.pixelSize: look.px(13)
                                    wrapMode: Text.Wrap
                                }
                            }

                            // Copies input (1..11,111)
                            Text {
                                textFormat: Text.PlainText
                                text: "Number of copies (1 to 11,111)"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                font.weight: Font.DemiBold
                            }

                            Field {
                                id: addCopiesField
                                look: root.look
                                Layout.preferredWidth: 200
                                code: true
                                hint: "10"
                                text: root.addCopies
                                onTextChanged: root.addCopies = text
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: root.addCopiesCheck.ok
                                    ? ("Supply on chain: " + ColUi.formatNumber(root.addCopiesCheck.supply) + " (1 master + " + ColUi.formatNumber(root.addCopiesCheck.copies) + " claimable)")
                                    : root.addCopiesCheck.error
                                color: root.addCopiesCheck.ok ? look.dim : look.brass
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                wrapMode: Text.Wrap
                            }

                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: root.addCostLine
                                color: root.addHasPerCopyCost && root.addPerCopyCostInfo.short ? look.brass : look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }

                            RowLayout {
                                visible: root.addBalanceShort
                                Layout.fillWidth: true
                                spacing: 10
                                Action {
                                    look: root.look
                                    label: "Refresh balance"
                                    busyLabel: "Checking…"
                                    working: root.balanceCheckAskedMs > 0
                                    onPressed: root.checkBalanceNow()
                                }
                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: Ui.walletSyncLine(root.coreSync)
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(13)
                                    wrapMode: Text.Wrap
                                }
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.addPictureMode === "files" && root.addPictures.length > 0 && !root.addPicturesChecking && !root.addFormCheck.ok && root.addFormCheck.pictureError !== "" && !root.addPerCopyCostInfo.short
                                Layout.fillWidth: true
                                text: root.addFormCheck.pictureError
                                color: look.brass
                                font.family: look.sans
                                font.pixelSize: look.px(13)
                                wrapMode: Text.Wrap
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.addLine !== "" && root.addShownAtForm
                                Layout.fillWidth: true
                                text: root.addLine
                                color: look.brass
                                font.family: look.sans
                                font.pixelSize: look.px(15)
                                font.weight: Font.DemiBold
                                wrapMode: Text.Wrap
                            }

                            RowLayout {
                                visible: root.addError !== "" && root.addShownAtForm
                                Layout.fillWidth: true
                                spacing: 10

                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: root.addError
                                    color: look.brass
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                    wrapMode: Text.Wrap
                                }

                                Action {
                                    look: root.look
                                    visible: !root.addBusy
                                    label: root.pendingCreate !== null ? "Resume" : "Try again"
                                    enabledNow: !root.colClaimBusy && !root.addProverWaiting
                                    onPressed: {
                                        if (root.pendingCreate !== null) root.startResumeCreate(true)
                                        else root.submitAddCollection(true)
                                    }
                                }
                            }

                            // The proving tools aren't ready (0.8.0): Add collection waits, and they install here.
                            Text {
                                textFormat: Text.PlainText
                                visible: root.addFormProverShown
                                Layout.fillWidth: true
                                text: ColUi.proverWaitLine("add", root.proverInstallConfigured, root.helperOutdated)
                                color: look.brass
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }

                            Action {
                                look: root.look
                                visible: root.addFormProverShown && root.proverInstallConfigured && !root.helperOutdated
                                label: "Install proving tools"
                                busyLabel: "Installing…"
                                working: root.installingProver
                                changes: true
                                busy: root.anyBusy
                                onPressed: root.startInstallProver()
                            }

                            Action {
                                look: root.look
                                visible: root.addFormProverShown && root.proverInstallConfigured && root.helperOutdated
                                label: "Update proving tools"
                                busyLabel: "Updating…"
                                working: root.installingProver
                                changes: true
                                busy: root.anyBusy
                                onPressed: root.startInstallProver()
                            }

                            Text {
                                textFormat: Text.PlainText
                                visible: root.addFormProverShown && root.installLine !== ""
                                Layout.fillWidth: true
                                text: root.installLine
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(14)
                                wrapMode: Text.Wrap
                            }

                            Action {
                                look: root.look
                                strong: true
                                label: "Add collection"
                                // Short: the line above says the rest.
                                busyLabel: root.addLine === ColUi.LOST_CREATE_LINE ? "Checking…" : "Adding…"
                                working: root.addBusy
                                enabledNow: !root.addBusy && !root.colClaimBusy && root.pendingCreate === null && root.addFormCheck.ok && !root.addProverWaiting
                                onPressed: root.submitAddCollection(true)
                            }
                        }
                    }
                }

                // Listed collections (visible to everyone; verified on chain)
                Rectangle {
                    visible: root.colListShown
                    Layout.fillWidth: true
                    implicitHeight: listCardCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: listCardCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 14

                        // Refresh goes under the title in a narrow window.
                        GridLayout {
                            id: colListHead
                            readonly property bool narrow: width < 320
                            Layout.fillWidth: true
                            columns: narrow ? 3 : 4
                            columnSpacing: 10
                            rowSpacing: 10

                            Text {
                                textFormat: Text.PlainText
                                text: "Collections"
                                color: look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(18)
                                font.weight: Font.DemiBold
                            }

                            Text {
                                textFormat: Text.PlainText
                                text: root.collectionsLoaded && (root.collectionsError === "" || root.mergedCollections.length > 0) ? ("(" + String(root.mergedCollections.length) + ")") : ""
                                color: look.dim
                                font.family: look.sans
                                font.pixelSize: look.px(15)
                            }

                            Item { Layout.fillWidth: true }

                            Action {
                                look: root.look
                                label: "Refresh"
                                busyLabel: "Checking…"
                                working: root.collectionsLoading
                                Layout.columnSpan: colListHead.narrow ? 3 : 1
                                onPressed: root.refreshCollections(null)
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.collectionsNotice !== ""
                            Layout.fillWidth: true
                            text: root.collectionsNotice
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.collectionsError !== ""
                            Layout.fillWidth: true
                            text: root.collectionsError
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.collectionsLoaded && !root.collectionsLoading && root.collectionsError === "" && root.collectionsNotice === "" && root.mergedCollections.length === 0
                            Layout.fillWidth: true
                            text: ColUi.EMPTY_COLLECTIONS_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            wrapMode: Text.Wrap
                        }

                        // The proving tools aren't ready (0.8.0): each Claim waits, and they install here,
                        // once for the list.
                        Text {
                            textFormat: Text.PlainText
                            visible: root.claimProverShown
                            Layout.fillWidth: true
                            text: ColUi.proverWaitLine("claim", root.proverInstallConfigured, root.helperOutdated)
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            visible: root.claimProverShown && root.proverInstallConfigured && !root.helperOutdated
                            label: "Install proving tools"
                            busyLabel: "Installing…"
                            working: root.installingProver
                            changes: true
                            busy: root.anyBusy
                            onPressed: root.startInstallProver()
                        }

                        Action {
                            look: root.look
                            visible: root.claimProverShown && root.proverInstallConfigured && root.helperOutdated
                            label: "Update proving tools"
                            busyLabel: "Updating…"
                            working: root.installingProver
                            changes: true
                            busy: root.anyBusy
                            onPressed: root.startInstallProver()
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.claimProverShown && root.installLine !== ""
                            Layout.fillWidth: true
                            text: root.installLine
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Repeater {
                            model: root.mergedCollections
                            delegate: Rectangle {
                                id: colCard
                                required property var modelData
                                readonly property bool bigOpen: root.colBigKey !== "" && root.colBigKey === String(modelData.config || "")
                                readonly property string claimNote: root.colClaimConfig !== modelData.config ? ""
                                    : (root.colClaimError !== "" ? root.colClaimError : root.colClaimLine)
                                // Its claim was sent, and without the proving tools Claim follows it (0.8.0).
                                readonly property bool followsSent: root.colProverWaiting && root.roomEntered
                                    && ColUi.showsClaim(modelData, root.heldCopiesKnown) && ColUi.sentClaimJob(root.colSentClaims, modelData.config) !== ""
                                Layout.fillWidth: true
                                implicitHeight: colRow.implicitHeight + 20 + (bigOpen ? bigArtCol.implicitHeight + 12 : 0)
                                radius: 6
                                color: colRowArea.containsMouse ? look.raised : look.slate
                                border.width: 1
                                border.color: modelData.isYours ? look.brass : look.line

                                // A press on the row opens its collection view (0.8.1). Under the row's
                                // own picture, links and Claim, which keep their presses.
                                MouseArea {
                                    id: colRowArea
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.openCollectionView(colCard.modelData.config)
                                }

                                // Narrow: your copy's line and Claim go under the picture and name.
                                GridLayout {
                                    id: colRow
                                    readonly property bool narrow: colCard.width < 560
                                    // Too narrow for words beside the picture: they go under it.
                                    readonly property bool oneColumn: colCard.width < 330
                                    anchors { left: parent.left; right: parent.right; top: parent.top; margins: 10 }
                                    columns: oneColumn ? 1 : (narrow ? 2 : 3)
                                    columnSpacing: 12
                                    rowSpacing: 8

                                    ColThumbCanvas {
                                        side: 120
                                        crop: true
                                        cornerColor: colCard.color
                                        pixels: root.cidArtCache[modelData.uri] || null
                                        fallbackLabel: "Art"
                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            enabled: String(modelData.uri || "").indexOf("cid://") === 0
                                            onClicked: root.toggleBigArt(modelData.config, modelData.uri)
                                        }
                                    }

                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 4

                                        RowLayout {
                                            Layout.fillWidth: true
                                            spacing: 8

                                            Text {
                                                textFormat: Text.PlainText
                                                text: modelData.name
                                                color: look.ink
                                                font.family: look.sans
                                                font.pixelSize: look.px(16)
                                                font.weight: Font.DemiBold
                                                Layout.fillWidth: true
                                                wrapMode: Text.Wrap
                                            }

                                            Rectangle {
                                                visible: modelData.isYours
                                                radius: 4
                                                color: look.raised
                                                border.width: 1
                                                border.color: look.brass
                                                implicitWidth: yoursTagText.implicitWidth + 12
                                                implicitHeight: yoursTagText.implicitHeight + 6

                                                Text {
                                                    id: yoursTagText
                                                    textFormat: Text.PlainText
                                                    anchors.centerIn: parent
                                                    text: "Yours"
                                                    color: look.brass
                                                    font.family: look.sans
                                                    font.pixelSize: look.px(12)
                                                    font.weight: Font.DemiBold
                                                }
                                            }
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            Layout.fillWidth: true
                                            text: "by " + ColUi.formatCreator(modelData.creator, root.lnsNames)
                                            color: look.dim
                                            font.family: look.sans
                                            font.pixelSize: look.px(13)
                                            wrapMode: Text.Wrap
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            Layout.fillWidth: true
                                            text: modelData.copiesLine + ((root.cidArtCache[modelData.uri] && root.cidArtCache[modelData.uri].isList) ? " · one picture per copy" : "")
                                            color: modelData.soldOut ? look.brass : look.dim
                                            font.family: look.sans
                                            font.pixelSize: look.px(13)
                                            wrapMode: Text.Wrap
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            visible: String(modelData.description || "") !== ""
                                            Layout.fillWidth: true
                                            text: String(modelData.description || "")
                                            color: look.dim
                                            font.family: look.sans
                                            font.pixelSize: look.px(13)
                                            wrapMode: Text.Wrap
                                        }

                                        // Mint v3: no Claim button; a Finisher collection says how to earn one.
                                        // A game's earlier collection (0.9.0, shown only while a copy is
                                        // held) says so beside the copy you hold.
                                        Text {
                                            textFormat: Text.PlainText
                                            visible: String(modelData.minter || "") !== ""
                                                && (modelData.heldCopy === null || (!!modelData.finisher && modelData.finisher.earlier === true))
                                            Layout.fillWidth: true
                                            Layout.topMargin: 4
                                            text: FinUi.earnLine(modelData.finisher)
                                            color: look.ink
                                            font.family: look.sans
                                            font.pixelSize: look.px(14)
                                            font.weight: Font.DemiBold
                                            wrapMode: Text.Wrap
                                        }

                                        Text {
                                            textFormat: Text.PlainText
                                            visible: colCard.claimNote !== ""
                                            Layout.fillWidth: true
                                            Layout.topMargin: 4
                                            text: colCard.claimNote
                                            color: root.colClaimError !== "" ? look.brass : (root.colClaimBusy ? look.ink : look.good)
                                            font.family: look.sans
                                            font.pixelSize: look.px(14)
                                            font.weight: Font.DemiBold
                                            wrapMode: Text.Wrap
                                        }

                                        Link {
                                            look: root.look
                                            visible: colCard.claimNote !== "" && root.colClaimError !== ""
                                            text: "Dismiss"
                                            onPressed: root.dismissClaimError()
                                        }

                                        // Its claim was sent and the proving tools aren't ready (0.8.0):
                                        // its Claim stays on and checks that claim.
                                        Text {
                                            textFormat: Text.PlainText
                                            visible: colCard.followsSent && colCard.claimNote === ""
                                            Layout.fillWidth: true
                                            Layout.topMargin: 4
                                            text: ColUi.SENT_CLAIM_LINE
                                            color: look.ink
                                            font.family: look.sans
                                            font.pixelSize: look.px(14)
                                            wrapMode: Text.Wrap
                                        }

                                        Link {
                                            look: root.look
                                            Layout.topMargin: 4
                                            text: "View collection"
                                            font.pixelSize: look.px(14)
                                            onPressed: root.openCollectionView(colCard.modelData.config)
                                        }
                                    }

                                    ColumnLayout {
                                        visible: (root.roomEntered && (modelData.heldCopy !== null || !modelData.soldOut))
                                            || (String(modelData.minter || "") !== "" && modelData.heldCopy !== null)
                                        Layout.columnSpan: colRow.narrow && !colRow.oneColumn ? 2 : 1
                                        Layout.fillWidth: colRow.narrow
                                        Layout.alignment: Qt.AlignVCenter
                                        spacing: 4

                                        Text {
                                            textFormat: Text.PlainText
                                            visible: modelData.heldCopy !== null
                                            Layout.fillWidth: true
                                            wrapMode: Text.Wrap
                                            text: ColUi.heldLine(modelData)
                                            color: look.good
                                            font.family: look.sans
                                            font.pixelSize: look.px(13)
                                            font.weight: Font.DemiBold
                                        }

                                        Action {
                                            look: root.look
                                            visible: ColUi.showsClaim(modelData, root.heldCopiesKnown)
                                            label: root.colClaimAskConfig === modelData.config ? "Claim again" : "Claim"
                                            // Short: the line under the collection's name says the rest. Following
                                            // a claim already sent is checking, not claiming.
                                            busyLabel: root.colClaimLine === ColUi.LOST_CLAIM_LINE || (root.colClaimJobId !== "" && root.colClaimJobId === ColUi.sentClaimJob(root.colSentClaims, modelData.config)) ? "Checking…" : "Claiming…"
                                            working: root.colClaimBusy && root.colClaimConfig === modelData.config
                                            // Off while the proving tools aren't ready (0.8.0), unless its claim was
                                            // already sent: the list's line says why.
                                            enabledNow: !root.colClaimBusy && !root.addBusy && !ColUi.claimWaitsForProver(modelData, root.colProverWaiting, root.colSentClaims)
                                            onPressed: root.startCollectionClaim(modelData)
                                        }
                                    }
                                }

                                // Big view: the picture at up to 480 px (512 px pixels), under the row.
                                ColumnLayout {
                                    id: bigArtCol
                                    visible: colCard.bigOpen
                                    anchors { left: parent.left; right: parent.right; top: colRow.bottom; margins: 10; topMargin: 12 }
                                    spacing: 6

                                    ColThumbCanvas {
                                        id: bigArtCanvas
                                        // Small pixel art at the largest whole multiple that fits (0.8.2).
                                        readonly property int artSide: PicAnim.wholeMultipleSide(pixels, Math.min(ColUi.BIG_VIEW_MAX, bigArtCol.width - 4))
                                        side: artSide > 0 ? artSide + 4 : Math.max(96, Math.min(ColUi.BIG_VIEW_MAX, bigArtCol.width))
                                        pixels: colCard.bigOpen ? (root.cidBigCache[colCard.modelData.uri] || null) : null
                                        fallbackLabel: root.cidBigError !== "" ? "Could not load" : "Loading…"
                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: root.toggleBigArt("", "")
                                        }
                                    }

                                    Text {
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        wrapMode: Text.Wrap
                                        readonly property var big: colCard.bigOpen ? (root.cidBigCache[colCard.modelData.uri] || null) : null
                                        text: root.cidBigError !== "" && big === null
                                            ? root.cidBigError
                                            : (big ? (big.sourceWidth + " × " + big.sourceHeight + " px · click the picture to close") : "Loading the picture from LEZ…")
                                        color: root.cidBigError !== "" && big === null ? look.brass : look.dim
                                        font.family: look.sans
                                        font.pixelSize: look.px(13)
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // ── Portraits tab body (0.8.0) ───────────────────────────────────
            ColumnLayout {
                id: portraitsTabCol
                visible: root.activeTab === ColUi.TAB_PORTRAITS
                Layout.fillWidth: true
                spacing: 18

                // 1. Seed, count, Generate
                Rectangle {
                    id: portraitFormCard
                    Layout.fillWidth: true
                    implicitHeight: portraitFormCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: portraitFormCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: "Portraits"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: PortUi.INTRO_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            text: "Seed"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            font.weight: Font.DemiBold
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 10

                            Field {
                                id: portraitSeedField
                                look: root.look
                                Layout.fillWidth: true
                                Layout.maximumWidth: 360
                                code: true
                                hint: "e.g. K7QH-2MXA"
                                text: root.portraitSeed
                                onTextChanged: { if (text !== root.portraitSeed) root.portraitError = ""; root.portraitSeed = text }
                                onAccepted: root.generatePortraits("generate", null)
                            }

                            Action {
                                look: root.look
                                label: "Shuffle"
                                busyLabel: "Drawing…"
                                working: root.portraitBusy === "shuffle"
                                enabledNow: root.portraitBusy === ""
                                onPressed: root.shufflePortraits()
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.portraitSeed !== "" && !root.portraitSeedCheck.ok
                            Layout.fillWidth: true
                            text: root.portraitSeedCheck.error
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            text: "How many portraits"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            font.weight: Font.DemiBold
                        }

                        Field {
                            id: portraitCountField
                            look: root.look
                            Layout.preferredWidth: 120
                            code: true
                            hint: PortUi.DEFAULT_COUNT
                            text: root.portraitCount
                            onTextChanged: { if (text !== root.portraitCount) root.portraitError = ""; root.portraitCount = text }
                            onAccepted: root.generatePortraits("generate", null)
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: root.portraitCount === "" || root.portraitCountCheck.ok ? PortUi.COUNT_HINT : root.portraitCountCheck.error
                            color: root.portraitCount === "" || root.portraitCountCheck.ok ? look.dim : look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            strong: root.portraits.length === 0
                            label: "Generate"
                            busyLabel: "Generating…"
                            working: root.portraitBusy === "generate"
                            enabledNow: root.portraitBusy === ""
                            onPressed: root.generatePortraits("generate", null)
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.portraitLine !== "" && root.portraitError === ""
                            Layout.fillWidth: true
                            text: root.portraitLine
                            color: root.portraitBusy !== "" ? look.brass : look.good
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            // Not a second time what already stands under its box.
                            visible: root.portraitError !== "" && !(root.portraitSeed !== "" && root.portraitError === root.portraitSeedCheck.error)
                                && !(root.portraitCount !== "" && root.portraitError === root.portraitCountCheck.error)
                            Layout.fillWidth: true
                            text: root.portraitError
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }
                    }
                }

                // 2. One portrait large, its traits and rarity, Replace / Remove
                Rectangle {
                    id: portraitBigCard
                    visible: root.portraitBigItem !== null
                    Layout.fillWidth: true
                    implicitHeight: portraitBigCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.brass

                    ColumnLayout {
                        id: portraitBigCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: root.portraitBigItem !== null ? ("Portrait #" + (root.portraitBig + 1)) : ""
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        PortraitCanvas {
                            id: portraitBigCanvas
                            pixel: PortUi.bigSide(portraitBigCol.width) / PortUi.GRID
                            pixels: root.portraitBigItem !== null ? root.portraitBigItem.pixels : null
                            MouseArea {
                                anchors.fill: parent
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.closePortrait()
                            }
                        }

                        Repeater {
                            model: root.portraitBigItem !== null ? root.portraitBigItem.traits : []
                            delegate: RowLayout {
                                Layout.fillWidth: true
                                spacing: 10
                                Text {
                                    textFormat: Text.PlainText
                                    Layout.preferredWidth: 110
                                    text: modelData.trait
                                    color: look.dim
                                    font.family: look.sans
                                    font.pixelSize: look.px(14)
                                }
                                Text {
                                    textFormat: Text.PlainText
                                    Layout.fillWidth: true
                                    text: modelData.value
                                    color: look.ink
                                    font.family: look.sans
                                    font.pixelSize: look.px(15)
                                    font.weight: Font.DemiBold
                                    wrapMode: Text.Wrap
                                }
                                Text {
                                    textFormat: Text.PlainText
                                    text: modelData.percent
                                    color: look.dim
                                    font.family: look.mono
                                    font.pixelSize: look.px(13)
                                }
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: root.portraitBigItem !== null ? (PortUi.oneInLine(root.portraitBigItem.oneIn) + " " + PortUi.pictureLine(root.portraitBigItem, root.portraitBig + 1, root.portraits.length) + ".") : ""
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(13)
                            wrapMode: Text.Wrap
                        }

                        Flow {
                            Layout.fillWidth: true
                            spacing: 10
                            Action {
                                look: root.look
                                label: "Replace"
                                busyLabel: "Replacing…"
                                working: root.portraitBusy === "replace"
                                enabledNow: root.portraitBusy === ""
                                onPressed: root.replacePortrait(root.portraitBig)
                            }
                            Action {
                                look: root.look
                                label: "Remove"
                                enabledNow: root.portraitBusy === ""
                                onPressed: root.removePortrait(root.portraitBig)
                            }
                            Action {
                                look: root.look
                                label: "Close"
                                onPressed: root.closePortrait()
                            }
                        }
                    }
                }

                // 3. The set, as a grid
                Rectangle {
                    id: portraitGridCard
                    Layout.fillWidth: true
                    implicitHeight: portraitGridCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: portraitGridCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: root.portraits.length > 0 ? ("Your portraits · " + PortUi.setSizeLine(root.portraits)) : "Your portraits"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(16)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.portraits.length === 0
                            Layout.fillWidth: true
                            text: PortUi.EMPTY_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Flow {
                            id: portraitGrid
                            visible: root.portraits.length > 0
                            Layout.fillWidth: true
                            spacing: 8

                            // A count model: each tile reads its portrait from root.portraits, so the
                            // pixel bytes stay a JS Uint8Array (an array model would convert them).
                            Repeater {
                                model: root.portraits.length
                                delegate: Column {
                                    id: portraitTile
                                    spacing: 2
                                    PortraitCanvas {
                                        pixel: 3
                                        pixels: index < root.portraits.length ? root.portraits[index].pixels : null
                                        selected: root.portraitBig === index || activeFocus
                                        activeFocusOnTab: true
                                        Accessible.role: Accessible.Button
                                        Accessible.name: "Portrait " + (index + 1)
                                        Keys.onReturnPressed: root.openPortrait(index)
                                        Keys.onSpacePressed: root.openPortrait(index)
                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: root.openPortrait(index)
                                        }
                                    }
                                    Text {
                                        textFormat: Text.PlainText
                                        text: "#" + (index + 1)
                                        color: root.portraitBig === index ? look.brass : look.dim
                                        font.family: look.mono
                                        font.pixelSize: look.px(12)
                                    }
                                }
                            }
                        }
                    }
                }

                // 4. Hand the set to the Collections tab's add form
                Rectangle {
                    id: portraitHandoffCard
                    visible: root.portraits.length > 0 || root.portraitHandoffError !== "" || root.portraitHandoffLine !== ""
                    Layout.fillWidth: true
                    implicitHeight: portraitHandoffCol.implicitHeight + 28
                    radius: 8
                    color: look.card
                    border.width: 1
                    border.color: look.line

                    ColumnLayout {
                        id: portraitHandoffCol
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
                        spacing: 12

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: "Make a collection"
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(18)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: PortUi.HANDOFF_LINE
                            color: look.dim
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            strong: root.portraits.length > 0
                            label: "Make a collection from these"
                            Layout.fillWidth: true
                            Layout.maximumWidth: implicitWidth
                            busyLabel: root.portraitHandoffLine === "Saving the pictures…" ? "Saving…" : "Checking…"
                            working: root.portraitBusy === "handoff"
                            enabledNow: root.portraitBusy === "" && root.portraits.length > 0
                            onPressed: root.makeCollectionFromPortraits()
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.portraitHandoffLine !== "" && root.portraitHandoffError === ""
                            Layout.fillWidth: true
                            text: root.portraitHandoffLine
                            color: root.portraitBusy === "handoff" ? look.brass : look.good
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            font.weight: Font.DemiBold
                            wrapMode: Text.Wrap
                        }

                        Text {
                            textFormat: Text.PlainText
                            visible: root.portraitHandoffError !== ""
                            Layout.fillWidth: true
                            text: root.portraitHandoffError
                            color: look.brass
                            font.family: look.sans
                            font.pixelSize: look.px(14)
                            wrapMode: Text.Wrap
                        }

                        Action {
                            look: root.look
                            visible: root.portraitHandoffError === PortUi.NOT_ENTERED_LINE
                            label: "Enter the room"
                            onPressed: root.goToEnterStep()
                        }
                    }
                }
            }

            // ── Your Pioneer tab body (unchanged) ────────────────────────────
            ColumnLayout {
                id: pioneerTabCol
                visible: root.activeTab === ColUi.TAB_PIONEER
                Layout.fillWidth: true
                spacing: 22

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
                // One row of four; two rows of two when their names don't fit.
                readonly property bool twoRows: width < 640
                Layout.preferredHeight: implicitHeight
                implicitHeight: twoRows ? stepGrid.implicitHeight + 16 : 68
                radius: 8
                color: look.card
                border.width: 1
                border.color: look.line

                GridLayout {
                    id: stepGrid
                    anchors { left: parent.left; right: parent.right; top: parent.top; leftMargin: 10; rightMargin: 10; topMargin: 8 }
                    height: stepBarCard.twoRows ? implicitHeight : 52
                    columns: stepBarCard.twoRows ? 2 : 4
                    columnSpacing: 4
                    rowSpacing: 4

                    Repeater {
                        model: root.stepsModel.steps
                        delegate: RowLayout {
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            // Four in a row share it by the length of their names.
                            Layout.preferredWidth: stepBarCard.twoRows ? 10 : stepName.implicitWidth + 17 + (index > 0 ? 10 : 0)
                            spacing: 4

                            readonly property bool isNow: modelData.state === "now"
                            readonly property bool isDone: modelData.state === "done"
                            readonly property bool isLater: modelData.state === "later"

                            Text {
                                textFormat: Text.PlainText
                                visible: index > 0 && !stepBarCard.twoRows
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
                                implicitHeight: stepWords.implicitHeight + 8
                                radius: 6
                                color: isNow ? look.raised : "transparent"
                                border.width: isNow ? 1 : 0
                                border.color: look.brass

                                ColumnLayout {
                                    id: stepWords
                                    anchors { fill: parent; leftMargin: 8; rightMargin: 8; topMargin: 4; bottomMargin: 4 }
                                    spacing: 2

                                    Text {
                                        id: stepName
                                        textFormat: Text.PlainText
                                        Layout.fillWidth: true
                                        text: root.stepGlyph(modelData.state) + " " + modelData.number + " " + modelData.title
                                        color: isNow ? look.ink : (isDone ? look.ink : look.dim)
                                        opacity: isLater ? 0.65 : 1.0
                                        font.family: look.sans
                                        font.pixelSize: look.px(12)
                                        font.weight: isNow ? Font.Bold : Font.Normal
                                        wrapMode: stepBarCard.twoRows ? Text.WordWrap : Text.NoWrap
                                        elide: stepBarCard.twoRows ? Text.ElideNone : Text.ElideRight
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

                    // The picture beside its facts; above them in a narrow window (390 px), where a
                    // row of 240 px and the facts ran off the card's right edge (0.9).
                    GridLayout {
                        readonly property bool narrow: artCol.width < 520
                        Layout.fillWidth: true
                        columns: narrow ? 1 : 2
                        columnSpacing: 18
                        rowSpacing: 14

                        Item {
                            Layout.alignment: Qt.AlignTop | Qt.AlignLeft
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
                visible: !root.usingNamesWallet && (root.helperOutdated || (!root.proverReady && root.proverMessage !== ""))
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
                        text: root.helperOutdated
                            ? "The proving tools need an update for Collections."
                            : root.proverMessage
                        // Something to install once is a step, not a fault.
                        color: root.proverInstallConfigured && !root.helperOutdated ? look.ink : look.alarm
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    Action {
                        look: root.look
                        visible: root.proverInstallConfigured && !root.helperOutdated
                        label: "Install proving tools"
                        busyLabel: "Installing…"
                        working: root.installingProver
                        changes: true
                        busy: root.anyBusy
                        onPressed: root.startInstallProver()
                    }

                    Action {
                        look: root.look
                        visible: root.proverInstallConfigured && root.helperOutdated
                        label: "Update proving tools"
                        busyLabel: "Updating…"
                        working: root.installingProver
                        changes: true
                        busy: root.anyBusy
                        onPressed: root.startInstallProver()
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.proverInstallConfigured && !root.helperOutdated && root.installLine === ""
                        Layout.fillWidth: true
                        text: Ui.PROVER_SHARED_NOTE
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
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
                readonly property bool typing: root.faucetOther || root.builtinPublicAccount === "" || root.faucetFieldAddress !== root.builtinPublicInitialKey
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
                            wrapMode: Text.WordWrap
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
                        text: root.ownFaucetClaimed ? Ui.faucetClaimedLine(root.faucetClaimedAmount) : root.stepFaucet.line
                        color: look.good
                        font.family: look.sans
                        font.pixelSize: look.px(15)
                        wrapMode: Text.Wrap
                    }

                    FactRow {
                        look: root.look
                        visible: step1Card.isInspecting && root.faucetFieldAddress !== ""
                        key: "Funded account"
                        value: root.faucetFieldAddress === root.builtinPublicInitialKey ? Ui.stripAccountPrefix(root.builtinPublicAccount) : root.faucetFieldAddress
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

                    // The wallet's own account by its address, as everywhere else; the faucet gets its
                    // initial key all the same. The box is only for another account (0.10.8).
                    RowLayout {
                        visible: step1Card.isNow && !step1Card.typing
                        Layout.fillWidth: true
                        spacing: 12
                        Text {
                            textFormat: Text.PlainText
                            Layout.fillWidth: true
                            text: "It goes to your Logos Pioneers account " + Ui.shortAccount(root.builtinPublicAccount)
                            color: look.ink
                            font.family: look.sans
                            font.pixelSize: look.px(15)
                            wrapMode: Text.Wrap
                        }
                        Link {
                            look: root.look
                            visible: !root.faucetClaimedNow
                            text: "Another account"
                            onPressed: { root.faucetOther = true; root.faucetFieldAddress = ""; faucetAddressField.forceActiveFocus() }
                        }
                    }

                    Field {
                        id: faucetAddressField
                        visible: step1Card.isNow && step1Card.typing
                        look: root.look
                        Layout.fillWidth: true
                        code: true
                        hint: "Public initial key or account address"
                        text: root.faucetFieldAddress
                        onTextChanged: if (text !== root.faucetFieldAddress) root.faucetFieldAddress = text
                    }

                    Link {
                        look: root.look
                        visible: step1Card.isNow && root.faucetOther && root.builtinPublicInitialKey !== "" && root.faucetState !== "asking"
                        text: "Back to my own account"
                        onPressed: {
                            root.faucetOther = false
                            root.setFaucetFieldAddress(root.builtinPublicInitialKey)
                            if (root.faucetState !== "waiting") { root.faucetState = ""; root.faucetLine = "" }
                        }
                    }

                    GridLayout {
                        columns: step1Card.width < 420 ? 1 : 2
                        columnSpacing: 12
                        rowSpacing: 10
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
                            wrapMode: Text.WordWrap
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
                        visible: step2Card.isNow && root.ownFaucetClaimed && !root.canAffordClaimNow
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
                        visible: step2Card.isNow && root.claimPrereq !== "" && !(root.ownFaucetClaimed && !root.canAffordClaimNow)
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
                            wrapMode: Text.WordWrap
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
                        hint: "Note for the room (optional)"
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
                            busyLabel: root.enterBusy ? "Proving and entering…" : "Entry on its way…"
                            working: root.enterBusy || root.entryOnItsWay
                            changes: true
                            busy: root.anyBusy
                            enabledNow: root.roomOpen && root.deployed && root.holdsNft && !root.roomEntered && !root.roomFull && !root.entryOnItsWay && root.canAffordEnterNow && root.messageCheck.ok && (root.usingNamesWallet || root.proverReady)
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
                            wrapMode: Text.WordWrap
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
                        value: root.balancesKnown ? Ui.formatLez(root.privateBalance) + Ui.onItsWayTail(root.pendingPrivateBalance) : "…"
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

                    // Get a top-up (0.9): more test LEZ for proofs, for an account the faucet paid before.
                    Text {
                        textFormat: Text.PlainText
                        visible: root.topupOfferedNow
                        Layout.fillWidth: true
                        text: Ui.topupHintLine(root.publicBalance, root.privateBalance, root.pendingPrivateBalance, root.topupInfo)
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(13)
                        wrapMode: Text.Wrap
                    }

                    Action {
                        objectName: "topupButton"
                        look: root.look
                        visible: root.topupOfferedNow
                        label: Ui.TOPUP_LABEL
                        busyLabel: Ui.TOPUP_BUSY_LABEL
                        working: root.topupBusy
                        enabledNow: !root.topupBusy
                        onPressed: root.requestTopup()
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.topupOfferedNow && root.topupLine !== "" && (root.sheetPhase === "" || root.sheetPhase === "gone")
                        Layout.fillWidth: true
                        text: root.topupLine
                        color: root.topupTone === "good" ? look.good : (root.topupTone === "bad" ? look.brass : look.ink)
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    // Once a day: when this wallet may ask again.
                    Text {
                        textFormat: Text.PlainText
                        visible: root.topupOfferedNow && root.topupNextLine !== "" && (root.sheetPhase === "" || root.sheetPhase === "gone")
                        Layout.fillWidth: true
                        text: root.topupNextLine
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

                    // Title, count and Refresh on one line; in a narrow window the count goes under the
                    // title and Refresh stays top right (0.9), or under the count when even those two don't
                    // fit (290 px, a 390 px Basecamp window). Measured from the items, not a fixed width.
                    GridLayout {
                        id: roomHead
                        readonly property bool narrow: roomCol.width < roomTitle.implicitWidth + roomCount.implicitWidth + roomRefreshBtn.implicitWidth + 3 * columnSpacing
                        readonly property bool tight: roomCol.width < roomTitle.implicitWidth + roomRefreshBtn.implicitWidth + 3 * columnSpacing
                        Layout.fillWidth: true
                        columns: 4
                        columnSpacing: 10
                        rowSpacing: 8

                        Text {
                            id: roomTitle
                            Layout.row: 0
                            Layout.column: 0
                            textFormat: Text.PlainText
                            text: "> THE ROOM"
                            color: "#4af626"
                            font.family: look.mono
                            font.pixelSize: look.px(18)
                            font.weight: Font.Bold
                            font.letterSpacing: 1.2
                        }

                        Rectangle {
                            id: roomCount
                            Layout.row: roomHead.narrow ? 1 : 0
                            Layout.column: roomHead.narrow ? 0 : 1
                            Layout.columnSpan: roomHead.narrow ? 4 : 1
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

                        Item {
                            Layout.row: 0
                            Layout.column: 2
                            Layout.fillWidth: true
                        }

                        Rectangle {
                            id: roomRefreshBtn
                            Layout.row: roomHead.tight ? 2 : 0
                            Layout.column: roomHead.tight ? 0 : 3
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
                        visible: root.roomError === "" && root.roomUnread > 0
                        Layout.fillWidth: true
                        text: "! " + Ui.roomUnreadLine(root.roomUnread)
                        color: "#ffb84d"
                        font.family: look.mono
                        font.pixelSize: look.px(14)
                        wrapMode: Text.Wrap
                    }

                    Text {
                        textFormat: Text.PlainText
                        visible: root.roomError === "" && root.roomUnread === 0 && root.roomEntries.length === 0
                        Layout.fillWidth: true
                        text: Ui.roomEmptyLine({ deployed: root.deployed, deployedKnown: root.deployedKnown, loaded: root.roomLoaded, total: root.roomTotal })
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

            } // end pioneerTabCol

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

    // An NFT another app asks to claim from a prompt (0.10.0): it has the window to itself.
    MintRequestSheet {
        id: mintSheet
        anchors.fill: parent
        look: root.look
        host: root
        coreModule: Ui.CORE_MODULE
        faucetUrl: root.faucetUrl
        namesWallet: root.namesWalletAvailable
        onPictureUriChanged: {
            root.ensureCidThumb(pictureUri)
            if (random) root.ensureCidBig(pictureUri)
        }
        onLanded: root.refreshCollections(null)
        pictureArt: root.cidArtCache[pictureUri] || null
        onOnItsWay: (prompt, random) => root.sentMint = { prompt: prompt, sentMs: Date.now(), random: random }
        onPaid: root.refreshActiveWalletBalances()
        picture: Component {
            ColThumbCanvas {
                side: mintSheet.side
                edge: true
                crisp: !mintSheet.random
                fallbackLabel: ""
                pixels: (mintSheet.random && root.cidBigCache[mintSheet.pictureUri]) || mintSheet.pictureArt
            }
        }
    }
}
