// SPDX-License-Identifier: MIT OR Apache-2.0
// 0.7.1 review findings 7, 6 and 4. The real functions are cut out of Main.qml and run with a
// stub module on a virtual clock:
// - 7: overlapping proof status polls (a slow module) must send the room entry once;
// - 6: a "ready" proof with no slot must stop the busy state with a plain line;
// - 4: a create or claim still running in the core is followed after a reopen or a busy start.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as PioUi from '../basecamp/qml/pioneers_ui.mjs';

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

function proofApp(replies, moduleDelayMs) {
  let now = 0;
  const q = [];
  const at = (ms, f) => q.push([now + ms, q.length, f]);
  const calls = [];
  const submits = [];
  const body = `
let activeProofReq = { request: 'p1', status: { state: 'proving' } };
let enterBusy = true, enterIsProblem = false, enterLine = '', usingNamesWallet = false;
let activeEnterReq = null, pendingProofMessage = 'gm', roomMessage = 'gm';
let proofPollInFlightSinceMs = 0, proofEntrySentFor = '';
const Date = { now: () => clock() };
const Ui = { enterStatusLine: () => 'line', PROOF_WITHOUT_SLOT_LINE };
const syncEnterPartTimer = () => {};
const submitRoomEnterCall = (slot, msg) => submits.push(slot);
const ensureSdk = () => ({ call(m, a, ok, err) {
  calls.push(a[0]);
  const r = replies(a[0], calls.length);
  at(moduleDelayMs, () => r === null ? err({ error: 'timeout' }) : ok(r));
} });
${cut('pollMembershipProof')}
return { poll: pollMembershipProof, ui: () => ({ enterBusy, enterIsProblem, enterLine, activeProofReq }),
  setReq(v) { activeProofReq = v } };`;
  const app = new Function('at', 'clock', 'calls', 'submits', 'replies', 'moduleDelayMs', 'PROOF_WITHOUT_SLOT_LINE', body)(at, () => now, calls, submits, replies, moduleDelayMs, PioUi.PROOF_WITHOUT_SLOT_LINE);
  return {
    app, calls, submits,
    run(untilMs, timerMs) {
      // The proof poll timer: every `timerMs` while the proof is followed and busy.
      for (let t = 0; t <= untilMs; t += timerMs) at(t - now, () => { if (app.ui().activeProofReq && app.ui().enterBusy) app.poll(); });
      while (q.length) {
        q.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
        const [t, , f] = q.shift();
        now = t;
        f();
      }
    }
  };
}

const ready = (id) => ({ request: id, status: { state: 'ready', proof: { slot: 'ab12' } } });

test('finding 7: polls while the module is slow send one status call at a time and one entry', () => {
  // The module answers each call 5 s late; the timer fires every 2 s.
  const sim = proofApp((id) => ready(id), 5000);
  sim.run(12000, 2000);
  assert.equal(sim.submits.length, 1, 'one room entry sent');
  assert.ok(sim.calls.length <= 2, 'no overlapping status calls (' + sim.calls.length + ')');
});

test('finding 7: a late reply for a proof no longer followed is ignored', () => {
  const sim = proofApp((id) => ready(id), 3000);
  sim.app.poll();
  sim.app.setReq(null); // the user started over meanwhile
  sim.run(0, 2000);
  assert.equal(sim.submits.length, 0);
});

test('finding 6: "ready" with no slot ends the busy state with a plain line', () => {
  const sim = proofApp((id) => ({ request: id, status: { state: 'ready' } }), 100);
  sim.app.poll();
  sim.run(0, 2000);
  const ui = sim.app.ui();
  assert.equal(sim.submits.length, 0);
  assert.equal(ui.enterBusy, false);
  assert.equal(ui.enterIsProblem, true);
  assert.equal(ui.enterLine, PioUi.PROOF_WITHOUT_SLOT_LINE);
});

test('finding 7: a status call that never answers is given up after 30 s', () => {
  let n = 0;
  let now = 0;
  const body = `
let activeProofReq = { request: 'p1' }, enterBusy = true, enterIsProblem = false, enterLine = '';
let usingNamesWallet = false, activeEnterReq = null, pendingProofMessage = '', roomMessage = '';
let proofPollInFlightSinceMs = 0, proofEntrySentFor = '';
const Date = { now: () => clock() };
const Ui = { enterStatusLine: () => '' };
const syncEnterPartTimer = () => {}, submitRoomEnterCall = () => {};
const ensureSdk = () => ({ call() { count() } });
${cut('pollMembershipProof')}
return pollMembershipProof;`;
  const poll = new Function('clock', 'count', body)(() => now, () => n++);
  poll(); now = 10000; poll(); now = 31000; poll();
  assert.equal(n, 2, 'a second call only after 30 s without an answer');
});

function adoptApp(jobs) {
  const body = `
let addBusy = false, addJobId = '', addError = 'x', addNotSeenSinceMs = 5, addLine = '', addName = '';
let colClaimBusy = false, colClaimJobId = '', colClaimError = 'x', colClaimRefused = true;
let colClaimNotSeenSinceMs = 5, colClaimConfig = '', colClaimName = '', colClaimLine = '';
let colClaimLastItem = null, statusRefreshes = 0, colSentClaims = [{ config: 'Cfg', job_id: 'k0' }], listRefreshes = 0, colSettledJobId = '';
const mergedCollections = [{ config: 'Other', name: 'Other' }, { config: 'Cfg', name: 'Orbit Postcards' }];
const refreshCoreStatus = () => { statusRefreshes++; };
const refreshCollections = () => { listRefreshes++; };
let stubMode = '';
const Ui = { CORE_MODULE: 'core' };
const ColUi = { addStatusLine: () => 'add', claimStatusLine: () => 'claim', stripPrefix: (s) => String(s || ''),
  withoutSentClaim: (l, c) => l.filter((x) => x.config !== c) };
const parseJson = (raw) => JSON.parse(raw);
const pollCollectionCreateJob = () => {}, pollCollectionClaimJob = () => {};
const callModule = (mod, m, a, cb) => { cb(JSON.stringify(Object.assign({ ok: true }, jobs[a[0]]))); return true; };
${cut('adoptCollectionJob')}
${cut('settleSeenClaim')}
${cut('adoptBusyJob')}
return { adoptCollectionJob, adoptBusyJob, ui: () => ({ addBusy, addJobId, addError, addLine, colClaimBusy, colClaimJobId, colClaimConfig, colClaimLine, colClaimError, colClaimRefused, colClaimLastItem, colClaimName, statusRefreshes, colSentClaims, listRefreshes }) };`;
  return new Function('jobs', body)(jobs);
}

test('finding 4: a running create or claim reported by status is followed', () => {
  const app = adoptApp({});
  app.adoptCollectionJob({ id: 'install-1', op: 'install', state: 'running' });
  assert.equal(app.ui().addBusy, false, 'other ops are not adopted');
  app.adoptCollectionJob({ id: 'c1', op: 'collection_create', state: 'done' });
  assert.equal(app.ui().addBusy, false, 'finished jobs are not adopted');
  // 0.8.0: a claim the status read just found on chain says how it ended, without being followed.
  app.adoptCollectionJob({ id: 'k0', op: 'collection_claim', state: 'failed', error: 'No copy came.', result: { config: 'Cfg' } });
  let seen = app.ui();
  assert.deepEqual([seen.colClaimBusy, seen.colClaimConfig, seen.colClaimError, seen.colClaimRefused, seen.colClaimName], [false, 'Cfg', 'No copy came.', true, 'Orbit Postcards']);
  assert.deepEqual(seen.colSentClaims, []);
  app.adoptCollectionJob({ id: 'k5', op: 'collection_claim', state: 'done', words: 'You hold copy #2 of Orbit Postcards.', result: { config: 'Cfg' } });
  app.adoptCollectionJob({ id: 'k5', op: 'collection_claim', state: 'done', words: 'You hold copy #2 of Orbit Postcards.', result: { config: 'Cfg' } });
  seen = app.ui();
  assert.deepEqual([seen.colClaimLine, seen.colClaimError, seen.colClaimRefused, seen.listRefreshes], ['You hold copy #2 of Orbit Postcards.', '', false, 1]);
  app.adoptCollectionJob({ id: 'c1', op: 'collection_create', state: 'running', words: 'Storing picture 3 of 100…' });
  let ui = app.ui();
  assert.equal(ui.addBusy, true);
  assert.equal(ui.addJobId, 'c1');
  assert.equal(ui.addError, '');
  assert.equal(ui.addLine, 'Storing picture 3 of 100…');
  app.adoptCollectionJob({ id: 'k1', op: 'collection_claim', state: 'running', words: 'Claiming…', result: { config: 'Cfg' } });
  ui = app.ui();
  assert.equal(ui.colClaimBusy, true);
  assert.equal(ui.colClaimJobId, 'k1');
  assert.equal(ui.colClaimConfig, 'Cfg');
  assert.equal(ui.colClaimRefused, false);
  // Try again shows for the followed claim if it fails, and it carries the collection's name.
  assert.equal(ui.colClaimLastItem && ui.colClaimLastItem.config, 'Cfg');
  assert.equal(ui.colClaimName, 'Orbit Postcards');
});

test('finding 4: a start refused as busy follows the step that runs', () => {
  const app = adoptApp({ k9: { id: 'k9', op: 'collection_claim', state: 'running', words: 'Asking the faucet…', result: { config: 'C' } } });
  app.adoptBusyJob({ ok: false, error: 'Another collection step is still running.' });
  assert.equal(app.ui().colClaimBusy, false, 'no busy_job, nothing to follow');
  app.adoptBusyJob(null);
  assert.equal(app.ui().statusRefreshes, 1, 'a start with no reply asks status, which names a step that did start');
  app.adoptBusyJob({ ok: false, busy_job: 'k9', busy_op: 'collection_claim' });
  assert.equal(app.ui().colClaimBusy, true);
  assert.equal(app.ui().colClaimJobId, 'k9');
});
