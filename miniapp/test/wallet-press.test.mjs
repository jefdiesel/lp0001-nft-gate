// SPDX-License-Identifier: MIT OR Apache-2.0
// 0.7.1 review finding 38: the first Claim / Enter presses after opening, while the wallet probe
// still waits for an absent `names` module (about 3.5 minutes), must give feedback at once and
// send ONE claim or proof, not one per press. The real functions are cut out of Main.qml and run
// on a virtual clock with a stub core (the review's own simulation, made a test).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as SDK from '../basecamp/qml/NamesWalletSDK.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';

const src = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');

function cut(name) {
  const i = src.indexOf('    function ' + name + '(');
  assert.ok(i > 0, 'Main.qml has function ' + name);
  let d = 0;
  let j = src.indexOf('{', src.indexOf(')', i));
  for (;; j++) {
    if (src[j] === '{') d++;
    if (src[j] === '}' && --d === 0) break;
  }
  return src.slice(i, j + 1);
}

// The wallet probe from startUp: "var s = ensureSdk()" to the end of its listWallets call.
function startupProbe() {
  const p0 = src.indexOf('var s = ensureSdk()', src.indexOf('            // 2. '));
  const l0 = src.indexOf('s.listWallets(function(probed) {', p0);
  assert.ok(p0 > 0 && l0 > p0, 'startUp probes the wallets');
  let d = 0;
  let j = src.indexOf('{', l0);
  for (;; j++) {
    if (src[j] === '{') d++;
    if (src[j] === '}' && --d === 0) break;
  }
  return src.slice(p0, j + 2).replace(/\banyBusy\b/g, '__anyBusy()');
}

function simulate(kind, returning) {
  let now = 0;
  const q = [];
  const at = (ms, f) => q.push([now + ms, q.length, f]);
  let granted = returning;
  let proposed = 0;
  let started = 0;
  let accessApprovals = 0;
  let accessPolls = 0;
  const env = (v) => JSON.stringify({ success: true, value: v });
  const acc = [
    { account: 'Public/A', account_kind: 'public' },
    { account: 'Private/B', account_kind: 'private' }
  ];
  function core(m, a) {
    if (m === 'get_config') return env({ wallet_sdk: { name: 'names-wallet', version: SDK.SDK_VERSION }, features: [] });
    if (m === 'granted_accounts') return env({ connected: granted, accounts: granted ? acc : [] });
    if (m === 'request_access') return env(granted ? { request: null, state: 'approved' } : { request: 'c1', state: 'pending' });
    if (m === 'approve_request') {
      if (a[0] === 'c1') {
        // As the real core: a request is approved once.
        if (accessApprovals++ > 0) return JSON.stringify({ success: false, value: null, error: "Request is already 'approved'." });
        granted = true;
      } else started++;
      return env({ request: a[0], state: a[0] === 'c1' ? 'approved' : 'running', kind: 'private_call' });
    }
    if (m === 'request_status') {
      // The first read of the access request still says pending (it answered before the
      // approval was stored), so the SDK reports `waiting` a second time.
      if (a[0] === 'c1' && accessPolls++ === 0) return env({ request: 'c1', state: 'pending' });
      return env({ request: a[0], state: a[0] === 'c1' ? (granted ? 'approved' : 'pending') : 'running' });
    }
    if (m === 'propose_private_call') { proposed++; return env({ request: 'claim' + proposed, state: 'pending', kind: 'private_call' }); }
    if (m === 'request_membership_proof') { proposed++; return env({ request: 'proof' + proposed, state: 'pending', kind: 'membership_proof', status: { state: 'pending' } }); }
    if (m === 'account_balances') return env([]);
    return env({});
  }
  const names = ['connectWalletForAction', 'approvePendingAccess', 'startClaim', 'approveClaimSheet',
    'startEnterRoom', 'approveProofAndEnterSheet', 'ensureSdk', 'selectWalletModule', 'currentConfigObject'];
  const stubs = `let walletStatus="checking",walletProblem="",walletConnected=false,activePublicAccount="A",activePrivateAccount="B",activeWalletModule="",usingNamesWallet=false,sdkInst=null,builtinPublicAccount="A",builtinPrivateAccount="B",builtinPublicInitialKey="",roomEntries=[],namesWalletAvailable=false;
let claimIsProblem,claimOfferBuiltin,enterOfferBuiltin,claimStartedNeedsShield,claimNeedsShieldNow=true,claimLastPartId,claimPartStartedMs,claimElapsedSeconds,activeClaimReq,claimBusy=false,claimLine="",claimAttempt=0,enterAttempt=0,pendingAccessRequest=null,pendingClaimRequest=null,pendingProofRequest,pendingEnterCallRequest,holdsNft=false,inspectStepId;
let enterIsProblem,enterLine="",enterBusy=false,roomOpen=true,messageCheck={ok:true},roomMessage="gm",activeProofReq,activeEnterReq,enterLastPartId,enterPartStartedMs,enterElapsedSeconds,pendingProofMessage;const syncEnterPartTimer=()=>{};
let nftProgram="1",gateProgram="1",mintProgram="1",roomProgram="1",roomState="1",collectionId="1",submissionId="00",artCid="";
const __anyBusy=()=>claimBusy||enterBusy;
const root={callModule:(...a)=>callModule(...a),applyGrantedAccounts(){},runLater:(f,ms)=>at(ms,f),set walletStatus(v){walletStatus=v},set walletProblem(v){walletProblem=v},set walletConnected(v){walletConnected=v},set activeWalletModule(v){activeWalletModule=v},set usingNamesWallet(v){usingNamesWallet=v}};
const oneShotTimer={createObject:(r,o)=>({start(){at(o.interval,()=>this.thenFn())}})};
const resolveBridge=()=>null,refreshActiveWalletBalances=()=>{},refreshCoreStatus=()=>{},setFaucetFieldAddress=()=>{},syncOwnRoomEntry=()=>{},refreshOwnLnsName=()=>{},resolveRoomEntryNames=()=>{},syncClaimPartTimer=()=>{},watchTx=()=>{};
function callModule(mod,m,a,cb,ms){ if(mod==="names"){at(ms||30000,()=>cb(""));return true;} at(0,()=>{const w=Math.max(clock(),busyTill)+150;busyTill=w;at(w-clock(),()=>cb&&cb(core(m,a)));});return true;}`;
  const run = new Function('SDK', 'Ui', 'at', 'core', 'clock', 'let busyTill=0;' + stubs + '\n' + names.map(cut).join('\n') + `
return { startClaim, startEnterRoom, ui: () => ({ claimBusy, claimLine, enterBusy, enterLine }), probe() { ${startupProbe()} } }`);
  const app = run(SDK, Ui, at, core, () => now);
  app.probe();
  const seen = [];
  for (const t of [10000, 15000, 20000]) at(t, () => { app[kind](); seen.push(app.ui()); });
  while (q.length && now < 260000) {
    q.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    const [t, , f] = q.shift();
    now = t;
    f();
  }
  return { proposed, started, seen, accessApprovals };
}

for (const returning of [false, true]) {
  const who = returning ? 'a returning user' : 'a new user';
  test(`three Claim presses while the wallet probe waits: one claim, busy at once (${who})`, () => {
    const r = simulate('startClaim', returning);
    assert.equal(r.proposed, 1, 'one claim proposed');
    assert.equal(r.started, 1, 'one claim started');
    assert.equal(r.seen[0].claimBusy, true, 'the first press shows busy at once');
    assert.ok(r.seen[0].claimLine !== '', 'and a line');
    assert.ok(r.accessApprovals <= 1, 'the access request is approved once');
  });
  test(`three Enter presses while the wallet probe waits: one proof, busy at once (${who})`, () => {
    const r = simulate('startEnterRoom', returning);
    assert.equal(r.proposed, 1, 'one proof requested');
    assert.equal(r.started, 1, 'one proof started');
    assert.equal(r.seen[0].enterBusy, true, 'the first press shows busy at once');
    assert.ok(r.accessApprovals <= 1, 'the access request is approved once');
  });
}
