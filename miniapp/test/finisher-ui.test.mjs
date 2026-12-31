// SPDX-License-Identifier: MIT OR Apache-2.0
// Finisher NFTs (0.7.2): the `lez.game.finish` words and checks, the mint v3 list rows, and the
// stub screens the Qt render uses.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import * as FinUi from '../basecamp/qml/finisher_ui.mjs';
import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as Networks from '../basecamp/qml/networks.mjs';
import * as Stub from '../basecamp/qml/StubModule.mjs';

const GAME = 'fe1ceb2d5b6231c208f69ac7aabaf102';
const ROOT = 'zz3MgqSM55CSwxPKiY3hPB534ZP2cnf5SNqKVtssaFuzPyNJiVv9p';
const REFEREE = '2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD';
const FIN_CFG = '5rgtCwddmHHBQUGVx4urwegDGtBundP7Qca8y99LHHSX';
const FIN_DEF = '8txFF6wdRoe529AWqUGbH6Z2cF3xeTJ2pNZ8SuUALeGz';
const ACCOUNT = 'BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH';

function run(extra = {}) {
  return { format: 'lns-game-replay/1', game_id: GAME, root: ROOT, end: { status: 'WON' }, runs: [[2, 40]], ...extra };
}

function params(extra = {}, runExtra = {}) {
  return {
    version: '1',
    game_root: 'cid://' + ROOT,
    game_id: GAME,
    name: 'gauntletrun',
    title: 'Gauntlet Run',
    replay: JSON.stringify(run(runExtra)),
    ...extra,
  };
}

test('a run from LNS Browser is checked before the core is asked, in plain words', () => {
  assert.equal(FinUi.checkParams(params()), '');
  // The root may come with or without cid:// on either side.
  assert.equal(FinUi.checkParams(params({ game_root: ROOT }, { root: 'cid://' + ROOT })), '');
  assert.match(FinUi.checkParams(params({ version: '2' })), /doesn't know/);
  assert.match(FinUi.checkParams(params({ replay: '' })), /no run record/);
  assert.match(FinUi.checkParams(params({ game_id: 'nothex' })), /no valid game id/);
  assert.match(FinUi.checkParams(params({ replay: '{not json' })), /isn't readable/);
  assert.match(FinUi.checkParams(params({ replay: '[1,2]' })), /isn't readable/);
  assert.match(FinUi.checkParams(params({}, { game_id: 'a'.repeat(32) })), /different game/);
  assert.match(FinUi.checkParams(params({}, { root: 'zzSomethingElse' })), /different copy of the game/);
  assert.match(FinUi.checkParams(params({ game_root: '' })), /different copy of the game/);
  // 65,536 characters is the limit; one more is refused with both numbers.
  const base = JSON.stringify(run({ pad: '' }));
  const exact = JSON.stringify(run({ pad: 'x'.repeat(FinUi.MAX_REPLAY_CHARS - base.length) }));
  assert.equal(exact.length, 65536);
  assert.equal(FinUi.checkParams(params({ replay: exact })), '');
  const over = JSON.stringify(run({ pad: 'x'.repeat(FinUi.MAX_REPLAY_CHARS - base.length + 1) }));
  const words = FinUi.checkParams(params({ replay: over }));
  assert.match(words, /65,537 characters, over the 65,536/);
  for (const w of [words, FinUi.checkParams(params({ version: '' }))]) {
    assert.ok(!/error|invalid|exception|undefined|null/i.test(w), w);
  }
});

test('the params are copied as the six strings only', () => {
  const p = FinUi.plainParams({ ...params(), version: 1, extra: 'drop me', title: null });
  assert.deepEqual(Object.keys(p), ['version', 'game_root', 'game_id', 'name', 'title', 'replay']);
  assert.equal(p.version, '1');
  assert.equal(p.title, '');
  assert.ok(Object.values(p).every((v) => typeof v === 'string'));
});

test('every answer LNS Browser reads has ok, state, message, replay_cid and number', () => {
  assert.deepEqual(FinUi.answer(true, 'Verified. Your Finisher NFT #2 is on its way: see Logos Pioneers → Collections.', 'cid://abc', 'verified', 2), {
    ok: true,
    state: 'verified',
    message: 'Verified. Your Finisher NFT #2 is on its way: see Logos Pioneers → Collections.',
    replay_cid: 'cid://abc',
    number: '2',
  });
  assert.deepEqual(FinUi.answer(false, FinUi.CANCELLED_LINE, '', FinUi.STATE_CANCELLED),
    { ok: false, state: 'cancelled', message: FinUi.CANCELLED_LINE, replay_cid: '', number: '' });
  assert.equal(FinUi.answer(false, '').message, 'Could not claim.');
  assert.equal(FinUi.answer('yes', 'x').ok, false);
  // A state that doesn't fit ok is never sent: ok: true is working at least, ok: false refused.
  assert.equal(FinUi.answer(true, 'x').state, 'working');
  assert.equal(FinUi.answer(true, 'x', '', 'refused').state, 'working');
  assert.equal(FinUi.answer(false, 'x', '', 'landed').state, 'refused');
  for (const st of ['working', 'verified', 'sent', 'landed']) assert.equal(FinUi.answer(true, 'x', '', st).state, st);
  for (const a of [FinUi.answer(true, 'x', '', 'landed', 7), FinUi.answer(false, 'y')]) {
    for (const k of ['state', 'message', 'replay_cid', 'number']) assert.equal(typeof a[k], 'string', k);
  }
});

test('the core answer is relayed as it is, and a missing one falls back plainly', () => {
  const core = { ok: true, state: 'working', message: 'The network did not answer. Press Try again.', replay_cid: 'zabc', number: '' };
  assert.deepEqual(FinUi.fromCore(core, { ok: false, message: 'no' }), core);
  assert.deepEqual(FinUi.fromCore({ ok: true, state: 'landed', message: 'You hold it.', replay_cid: '', number: '2' }).number, '2');
  // An older core (no answer object): the fallback, with its state.
  const fb = FinUi.fromCore(undefined, { ok: true, message: 'Verified.', replayCid: 'zabc', state: 'verified', number: 3 });
  assert.deepEqual(fb, { ok: true, state: 'verified', message: 'Verified.', replay_cid: 'zabc', number: '3' });
  assert.equal(FinUi.fromCore(null, { ok: false, message: 'Refused.' }).state, 'refused');
  assert.equal(FinUi.fromCore({ ok: 'true', message: 1 }, { ok: false, message: 'x' }).ok, false);
});

test('the 0.7.2 words the stub screens show are the core own sentences', () => {
  const core = ['jobs.rs', 'finisher.rs']
    .map((f) => readFileSync(new URL('../basecamp/core/rust-lib/core/src/' + f, import.meta.url), 'utf8')).join('\n');
  for (const line of [FinUi.HOLDING_STOPPED_LINE, FinUi.ROOT_FORM_LINE, FinUi.ALREADY_WORKING_LINE, FinUi.TIMED_OUT_LINE,
    FinUi.LEFT_PAID_LINE, FinUi.REFEREE_UNREACHABLE_LINE]) {
    assert.ok(core.includes(JSON.stringify(line).replace(/\\u2192/g, '→')), line);
  }
  // Said once each (0.7.2c: "nothing is paid twice" came twice in one answer).
  for (const line of [FinUi.LEFT_PAID_LINE, FinUi.REFEREE_UNREACHABLE_LINE, FinUi.ENDED_LINE, FinUi.SHEET_WAITED_LINE]) {
    assert.ok((line.match(/twice|paid again/g) || []).length <= 1, line);
  }
  for (const line of [FinUi.HOLDING_STOPPED_LINE, FinUi.ROOT_FORM_LINE, FinUi.ALREADY_WORKING_LINE, FinUi.ALREADY_SHOWING_LINE,
    FinUi.CHECKING_LINE]) {
    assert.ok(!/helper|status|None|rpc/i.test(line), line);
  }
});

test('the sheet shows the account, both fees and the total, and says when LEZ is short', () => {
  const quote = {
    ok: true, title: 'Gauntlet Run', account: 'Public/' + ACCOUNT, balance: '25000000', enough: true,
    costs: { storage: '3890000', holding: '2000000', total: '5890000' },
    reuse_replay: false, replay_bytes: 42250,
    collection: { description: 'For everyone who finishes Gauntlet Run.' },
  };
  const s = FinUi.sheetModel(quote);
  assert.equal(s.title, 'Claim your Finisher NFT for Gauntlet Run');
  assert.equal(s.account, ACCOUNT);
  assert.match(s.accountLine, /^Main Pioneers account BVi17q/);
  assert.match(s.accountLine, /holds 25,000,000 LEZ/);
  assert.deepEqual(s.lines.map((l) => l.label), ['Run record', 'NFT holding', 'Total']);
  assert.equal(s.lines[0].value, 'about 3,890,000 LEZ to store it (42,250 bytes)');
  assert.equal(s.lines[1].value, 'about 2,000,000 LEZ to open it');
  assert.equal(s.lines[2].value, 'about 5,890,000 LEZ');
  assert.equal(s.needsMore, false);
  assert.equal(s.shortLine, '');
  assert.equal(s.description, 'For everyone who finishes Gauntlet Run.');

  const short = FinUi.sheetModel({ ...quote, balance: '1200000' });
  assert.equal(short.needsMore, true);
  assert.match(short.shortLine, /holds 1,200,000 LEZ; this needs about 5,890,000 LEZ\. Get test LEZ first/);

  // A retry: the run record is stored and the holding open, so nothing is paid twice.
  const again = FinUi.sheetModel({ ...quote, reuse_replay: true, costs: { storage: '0', holding: '0', total: '0' } });
  assert.equal(again.lines[0].value, 'already stored: nothing to pay');
  assert.equal(again.lines[1].value, 'already open: nothing to pay');
  assert.equal(again.lines[2].value, 'nothing to pay');
  assert.equal(again.needsMore, false);

  const unknown = FinUi.sheetModel({ ...quote, balance: undefined });
  assert.equal(unknown.needsMore, false);
  assert.match(unknown.shortLine, /Could not read your balance/);
});

test('saved claims read as one plain line each, with Try again only where it can work', () => {
  const landed = FinUi.claimRow({ game_id: GAME, title: 'Gauntlet Run', state: 'landed', number: 2 });
  assert.equal(landed.line, 'You hold Finisher NFT #2.');
  assert.equal(landed.tone, 'good');
  assert.equal(landed.canRetry, false);
  const sent = FinUi.claimRow({ game_id: GAME, title: 'Gauntlet Run', state: 'sent', number: 2, can_retry: true });
  assert.equal(sent.line, 'Verified. Finisher NFT #2 is on its way.');
  assert.equal(sent.tone, 'pending');
  assert.equal(sent.canRetry, false);
  assert.equal(sent.onItsWay, true);
  // One line, the newest state (0.9): the referee's note replaces "Verified" when it has one.
  const waiting = FinUi.claimRow({ game_id: GAME, state: 'verified', note: 'You finished Gauntlet Run: the referee is waiting for its funds.' });
  assert.equal(waiting.line, 'You finished Gauntlet Run: the referee is waiting for its funds.');
  assert.equal(waiting.note, undefined, 'no second line');
  assert.equal(FinUi.claimRow({ state: 'landed', number: 2, note: 'old words' }).line, 'You hold Finisher NFT #2.');
  assert.match(FinUi.claimRow({ state: 'sent', unreachable: true, note: 'old words' }).line, /couldn't be reached/);
  const busy = FinUi.claimRow({ game_id: GAME, title: '', message: 'The referee is busy.', can_retry: true });
  assert.equal(busy.title, 'this game');
  assert.equal(busy.tone, 'pending');
  assert.equal(busy.canRetry, true);
  const lost = FinUi.claimRow({ game_id: GAME, message: 'It did not finish the game.', can_retry: false });
  assert.equal(lost.tone, 'dim');
  assert.equal(lost.canRetry, false);
  assert.equal(FinUi.stepLine('storing', ''), 'Storing your run record…');
  assert.equal(FinUi.stepLine('asking', ''), 'The referee is replaying your run…');
  assert.equal(FinUi.stepLine('other', 'Own words'), 'Own words');
  assert.ok(FinUi.acceptedState('verified') && FinUi.acceptedState('sent') && FinUi.acceptedState('landed'));
  assert.ok(!FinUi.acceptedState('') && !FinUi.acceptedState('failed'));
});

test('a Finisher collection says how to earn one instead of a Claim button', () => {
  assert.equal(FinUi.finishToEarnLine('Gauntlet Run'), 'Finish Gauntlet Run in LNS Browser to earn one');
  assert.equal(FinUi.finishToEarnLine(''), 'Finish this game in LNS Browser to earn one');
  assert.equal(FinUi.sheetTitle(''), 'Claim your Finisher NFT for this game');
  assert.equal(FinUi.askedByLine('LNS Browser'), 'Asked by LNS Browser in Basecamp');
  // What Basecamp really hands over is the module name (0.10.8).
  assert.equal(FinUi.askedByLine('lns_browser'), 'Asked by LNS Browser in Basecamp');

  const list = [
    {
      config: FIN_CFG, definition: FIN_DEF, creator: REFEREE, name: 'Gauntlet Run Finishers',
      uri: 'cid://zz3MgqSM55CSwxPK', copies: 100000, minted: 1, records_copies: true, minter: REFEREE,
      description: 'For everyone who finishes Gauntlet Run (lns://gauntletrun) in LNS Browser.',
      finisher: { game_id: GAME, name: 'gauntletrun', title: 'Gauntlet Run' },
    },
    // Over the 11,111 cap without a minter: dropped as before.
    { config: '6zUL7Z7LoFk6cNXqVHY25pVrDzazwx5ugrSUFJU2CdoS', creator: REFEREE, name: 'Too Big', copies: 100000, minted: 0 },
    // Over the minter cap too.
    { config: '8pen1bv4Fbw6rQGmh87iV9hHJmbWWWLJr4qPfZ9iz6yN', creator: REFEREE, name: 'Far Too Big', copies: 1000001, minted: 0, minter: REFEREE },
  ];
  const merged = ColUi.mergeCollectionsList(list, [], ACCOUNT);
  assert.equal(merged.items.length, 1);
  assert.equal(merged.dropped, 2);
  const fin = merged.items[0];
  assert.equal(fin.minter, REFEREE);
  assert.equal(fin.copiesLine, '1 printed so far');
  assert.equal(fin.description, 'For everyone who finishes Gauntlet Run (lns://gauntletrun) in LNS Browser.');
  assert.deepEqual(fin.finisher, { gameId: GAME, name: 'gauntletrun', title: 'Gauntlet Run' });
  assert.equal(FinUi.earnLine(fin.finisher), 'Finish Gauntlet Run in LNS Browser to earn one');
  // 0.10.5: another app's game (its words name no LNS Browser) doesn't send people to LNS Browser.
  const darts = ColUi.mergeCollectionsList([{ ...list[0], name: 'Parallel Shelf Darts',
    description: "For readers who beat Bagira at darts in Parallel Shelf. The darts are counted, but not seen: it goes on the player's word.",
    finisher: { game_id: GAME, name: 'shelfdarts', title: 'Parallel Shelf Darts' } }], [], ACCOUNT).items[0];
  assert.equal(FinUi.earnLine(darts.finisher), 'Finish Parallel Shelf Darts to earn one');
  assert.equal(FinUi.copyKindLine(darts.finisher), 'A Finisher NFT, printed by the referee for finishing Parallel Shelf Darts.');
  assert.equal(ColUi.showsClaim(fin, true), false);
  // A bad game id is no Finisher info (the row then says only its minter prints copies).
  const odd = ColUi.mergeCollectionsList([{ ...list[0], finisher: { game_id: 'xyz' } }], [], ACCOUNT).items[0];
  assert.equal(odd.finisher, null);
  // A held Finisher copy shows with its number.
  const held = ColUi.mergeCollectionsList(list.slice(0, 1), [{ config: FIN_CFG, holding: ACCOUNT, copy_number: 2 }], ACCOUNT).items[0];
  assert.equal(held.heldCopyNumber, 2);
});

test('mint v3 is in the network profile, the same id as the core default', () => {
  const cfg = Networks.resolveConfig(Networks.NETWORKS[Networks.DEFAULT_NETWORK], {});
  const configRs = readFileSync(new URL('../basecamp/core/rust-lib/core/src/config.rs', import.meta.url), 'utf8');
  const m = configRs.match(/mint_program_v3:\s*"([1-9A-HJ-NP-Za-km-z]{32,44})"\.to_owned\(\)/);
  const v2 = configRs.match(/mint_program_v2:\s*"([1-9A-HJ-NP-Za-km-z]{32,44})"\.to_owned\(\)/);
  assert.ok(m, 'config.rs has a mint v3 default');
  assert.equal(cfg.mintProgramV3, m[1]);
  assert.equal(cfg.mintProgramV3, '7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx');
  assert.equal(cfg.mintProgramV2, v2[1]);
});

test('the Finisher stub screens: a listed Finisher collection, a sheet, a short balance and a too-long run', () => {
  for (const mode of FinUi.FINISHER_STUB_MODES) assert.ok(FinUi.isFinisherStubMode(mode));
  assert.ok(!FinUi.isFinisherStubMode('collections-list-3'));
  assert.ok(!ColUi.isCollectionStubMode('finisher-list'));

  const call = (b, method, args) => {
    let out = null;
    b.callModuleAsync('logos_pioneers_core', method, args, (r) => { out = JSON.parse(r); });
    return out;
  };
  const b = Stub.createStubBridge('finisher-list');
  const list = call(b, 'collections_list', []);
  const merged = ColUi.mergeCollectionsList(list.collections, [], ACCOUNT).items;
  assert.equal(merged[0].name, 'Gauntlet Run Finishers');
  assert.equal(merged[0].definition, FIN_DEF);
  assert.equal(ColUi.showsClaim(merged[0], true), false);

  const p = Stub.stubFinisherParams('finisher-sheet');
  assert.equal(FinUi.checkParams(p), '');
  assert.ok(Object.values(p).every((v) => typeof v === 'string'));
  const long = Stub.stubFinisherParams('finisher-too-long');
  assert.ok(long.replay.length > FinUi.MAX_REPLAY_CHARS);
  assert.match(FinUi.checkParams(long), /over the 65,536/);

  const shortB = Stub.createStubBridge('finisher-sheet-short');
  const q = call(shortB, 'finisher', ['quote', JSON.stringify(Stub.stubFinisherParams('finisher-sheet-short'))]);
  assert.equal(FinUi.sheetModel(q).needsMore, true);
  const okQ = call(Stub.createStubBridge('finisher-sheet'), 'finisher', ['quote', JSON.stringify(p)]);
  assert.equal(FinUi.sheetModel(okQ).needsMore, false);

  const accepted = Stub.createStubBridge('finisher-accepted');
  const started = call(accepted, 'start', ['finisher_claim', JSON.stringify(p)]);
  const job = call(accepted, 'job', [started.job_id]);
  assert.equal(job.state, 'done');
  assert.match(job.words, /^Verified\. Your Finisher NFT #2 is on its way/);

  const retry = Stub.createStubBridge('finisher-retry');
  const claims = call(retry, 'finisher', ['claims', '{}']);
  assert.equal(FinUi.claimRow(claims.claims[0]).canRetry, true);
});

test('Main.qml serves the intent once, answers by 9 minutes, and never in a stub screen', () => {
  const main = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8');
  assert.ok(main.includes('import "finisher_ui.mjs" as FinUi'));
  assert.ok(main.includes('if (intent !== FinUi.INTENT) return'));
  assert.ok(main.includes('target: root.stubMode === "" && typeof logos !== "undefined" && logos ? logos : null'));
  assert.ok(main.includes('if (stubMode !== "" || typeof logos === "undefined" || !logos || !logos.respond) return'));
  assert.ok(main.includes('FinUi.ANSWER_BY_MS'));
  assert.ok(main.includes('"start", ["finisher_claim", JSON.stringify(args)]'));
  assert.ok(main.includes('"finisher", ["quote", JSON.stringify(finIntent.params)]'));
  assert.ok(main.includes('label: finSheetCard.lineTone === "bad" ? "Try again" : "Claim"'));
  assert.ok(main.includes('busyLabel: "Claiming…"'));
});

test('the 0.7.2 stub screens: a second request, a stopped step and a cid:// root', () => {
  const call = (b, method, args) => {
    let out = null;
    b.callModuleAsync('logos_pioneers_core', method, args, (r) => { out = JSON.parse(r); });
    return out;
  };
  for (const mode of ['finisher-duplicate', 'finisher-stopped', 'finisher-root-refused']) {
    assert.ok(FinUi.isFinisherStubMode(mode), mode);
  }
  const p = Stub.stubFinisherParams('finisher-duplicate');
  const dup = Stub.createStubBridge('finisher-duplicate');
  const running = call(dup, 'job', [call(dup, 'start', ['finisher_claim', JSON.stringify(p)]).job_id]);
  assert.equal(running.state, 'running');
  assert.equal(running.step, 'holding');

  const stopped = Stub.createStubBridge('finisher-stopped');
  const job = call(stopped, 'job', [call(stopped, 'start', ['finisher_claim', JSON.stringify(p)]).job_id]);
  assert.equal(job.state, 'failed');
  assert.equal(job.error, FinUi.HOLDING_STOPPED_LINE);
  assert.deepEqual([job.result.answer.ok, job.result.answer.state], [true, 'working']);
  assert.equal(FinUi.claimRow(call(stopped, 'finisher', ['claims', '{}']).claims[0]).canRetry, true);
  assert.equal(call(stopped, 'finisher', ['balance', '{}']).balance, '25000000');

  const rootP = Stub.stubFinisherParams('finisher-root-refused');
  assert.equal(FinUi.checkParams(rootP), '', 'the app check lets it through; the core refuses it');
  assert.ok(JSON.parse(rootP.replay).root.startsWith('cid://'));
  const q = call(Stub.createStubBridge('finisher-root-refused'), 'finisher', ['quote', JSON.stringify(rootP)]);
  assert.deepEqual([q.ok, q.message, q.answer.state], [false, FinUi.ROOT_FORM_LINE, 'refused']);
});

test('0.7.2c: a saved claim answers by itself while Logos Pioneers is busy', () => {
  const G = 'fe1ceb2d5b6231c208f69ac7aabaf102';
  const own = { ok: true, state: 'landed', message: 'You hold it.', replay_cid: 'zabc', number: '2' };
  assert.deepEqual(FinUi.savedAnswer([{ game_id: G.toUpperCase(), answer: own }], G), own);
  // The core says nothing was paid for it: no answer of its own.
  assert.equal(FinUi.savedAnswer([{ game_id: G, state: '', replay_cid: '', answer: null }], G), null);
  // An older core's row: its state, or "working" once paid for in part.
  const old = FinUi.savedAnswer([{ game_id: G, state: 'verified', number: 4, message: 'Verified.', replay_cid: 'z' }], G);
  assert.deepEqual([old.ok, old.state, old.number], [true, 'verified', '4']);
  const paid = FinUi.savedAnswer([{ game_id: G, state: '', holding_open: true }], G);
  assert.deepEqual([paid.ok, paid.state, paid.message], [true, 'working', FinUi.LEFT_PAID_LINE]);
  assert.equal(FinUi.savedAnswer([{ game_id: G, state: '' }], G), null);
  assert.equal(FinUi.savedAnswer([], G), null);
  assert.equal(FinUi.savedAnswer(null, G), null);
  assert.equal(FinUi.savedAnswer([{ game_id: G, answer: own }], ''), null);
  // A malformed answer from the core is never passed on as it is.
  assert.equal(FinUi.savedAnswer([{ game_id: G, answer: { ok: 'true', message: 1 } }], G), null);
});

test('0.7.2c: a claim the referee lost or could not be asked about never reads "on its way" as if all were well', () => {
  const G = 'fe1ceb2d5b6231c208f69ac7aabaf102';
  const lost = FinUi.claimRow({ game_id: G, state: 'verified', number: 2, lost: true });
  assert.match(lost.line, /no longer has your claim/);
  assert.equal(lost.onItsWay, true);
  assert.equal(lost.lost, true);
  const down = FinUi.claimRow({ game_id: G, state: 'sent', number: 2, unreachable: true, lost: true });
  assert.match(down.line, /couldn't be reached/);
  assert.match(down.line, /Check now/);
  assert.equal(down.unreachable, true, 'its Check now shows even while watched');
  assert.equal(lost.unreachable, false);
  assert.equal(FinUi.claimRow({ game_id: G, state: 'landed', number: 2, lost: true }).lost, false);
  // Given up: the core's words, with Try again.
  const gaveUp = FinUi.claimRow({ game_id: G, state: '', can_retry: true, message: FinUi.REFEREE_UNREACHABLE_LINE });
  assert.deepEqual([gaveUp.canRetry, gaveUp.onItsWay], [true, false]);
});

test('0.7.2c: the short-of-LEZ line shows what the account holds now', () => {
  const quote = { ok: true, title: 'Gauntlet Run', account: ACCOUNT, balance: '1200000', enough: false,
    costs: { storage: '3890000', holding: '2000000', total: '5890000' }, reuse_replay: false, replay_bytes: 42250 };
  assert.match(FinUi.sheetModel(quote).shortLine, /holds 1,200,000 LEZ; this needs about 5,890,000 LEZ\. Get test LEZ first/);
  const later = FinUi.sheetModel(quote, '3000000');
  assert.match(later.shortLine, /holds 3,000,000 LEZ; this needs about 5,890,000 LEZ\. Get test LEZ first/);
  assert.match(later.shortLine, /Claim turns on by itself/);
  assert.equal(later.needsMore, true, 'the quote decides; a new quote turns Claim on');
  assert.match(FinUi.FAUCET_SENT_LINE, /by itself/);
});

test('0.7.2c stub screens: an ended sheet, a held copy named by the referee, an unreachable referee', () => {
  const call = (b, method, args) => {
    let out = null;
    b.callModuleAsync('logos_pioneers_core', method, args, (r) => { out = JSON.parse(r); });
    return out;
  };
  for (const m of ['finisher-ended', 'finisher-already', 'finisher-unreachable']) assert.ok(FinUi.isFinisherStubMode(m), m);
  const ended = Stub.createStubBridge('finisher-ended');
  const p = Stub.stubFinisherParams('finisher-ended');
  const started = call(ended, 'start', ['finisher_claim', JSON.stringify(p)]);
  const job = call(ended, 'job', [started.job_id]);
  assert.equal(job.state, 'failed');
  assert.deepEqual([job.result.answer.ok, job.result.answer.state], [false, 'refused']);

  const already = Stub.createStubBridge('finisher-already');
  const q = call(already, 'finisher', ['quote', JSON.stringify(Stub.stubFinisherParams('finisher-already'))]);
  assert.deepEqual([q.already, q.title, q.answer.state, q.answer.number], [true, 'Gauntlet Run', 'landed', '2']);

  const down = Stub.createStubBridge('finisher-unreachable');
  const rows = call(down, 'finisher', ['claims', '{}']).claims.map(FinUi.claimRow);
  assert.deepEqual([rows[0].canRetry, rows[0].line], [true, FinUi.REFEREE_UNREACHABLE_LINE]);
  assert.match(rows[1].line, /couldn't be reached/);
  assert.equal(rows[1].title, 'Sky Run');
});

test('0.8.2: a game NFT claim needs no proving tools, and no stub screen waits for them', () => {
  // Nothing is left of the 0.7.2e sheet and claims-card prover words or checks.
  for (const k of ['PROVER_SHEET_LINE', 'PROVER_SHEET_UPDATE_LINE', 'PROVER_SHEET_NO_DOWNLOAD_LINE', 'CLAIMS_PROVER_LINE',
    'CLAIMS_PROVER_UPDATE_LINE', 'CLAIMS_PROVER_NO_DOWNLOAD_LINE', 'PROVER_RECHECK_MS', 'SHEET_WAITED_PROVER_LINE',
    'PROVER_MISSING_LINE', 'PROVER_MISSING_PAID_LINE', 'proverSheetLine', 'claimsProverLine', 'sheetNeedsProver',
    'claimNeedsProver', 'anyClaimNeedsProver', 'proverRetryLine']) {
    assert.equal(FinUi[k], undefined, k);
  }
  const src = readFileSync(new URL('../basecamp/qml/finisher_ui.mjs', import.meta.url), 'utf8');
  assert.ok(!/proving tools aren't|Install them here|Update them here/.test(src));
  for (const mode of ['finisher-sheet-prover', 'finisher-retry-prover']) {
    assert.equal(FinUi.isFinisherStubMode(mode), false, mode);
  }
  const stubSrc = readFileSync(new URL('../basecamp/qml/StubModule.mjs', import.meta.url), 'utf8');
  assert.ok(!/finisher-(sheet|retry)-prover|FINISHER_NO_PROVER_MODES/.test(stubSrc));
  assert.equal(FinUi.findClaim([{ game_id: GAME }], GAME.toUpperCase()).game_id, GAME);
  assert.equal(FinUi.findClaim([], GAME), null);
  // The first check says it can take a while.
  assert.equal(FinUi.CHECKING_LINE, 'Checking this run… The first time can take up to a minute.');
});

test('0.8.2: a claim the core just answered takes its place in the claims list', () => {
  const B = '00112233445566778899aabbccddeeff';
  const sent = { game_id: GAME, title: 'Gauntlet Run', state: 'sent', number: 4, note: 'Printing.', can_retry: false };
  const other = { game_id: B, title: 'Sky Run', state: 'verified', number: 5 };
  const list = [sent, other];
  // A full claim (finisher status) replaces its game's, in place; the others stay as they were.
  const landed = { ...sent, state: 'landed', note: '', message: 'Your Finisher NFT #4 for Gauntlet Run is in Logos Pioneers → Collections.' };
  const merged = FinUi.withClaim(list, { ...landed, game_id: GAME.toUpperCase() });
  assert.deepEqual(merged.map((c) => c.state), ['landed', 'verified']);
  assert.equal(merged[1], other);
  assert.deepEqual(FinUi.shownClaims(merged).map((c) => c.game_id), [B], 'landed: no longer on its way in the card');
  assert.deepEqual(list.map((c) => c.state), ['sent', 'verified'], 'the old list is left as it was');
  // A game the list doesn't have yet comes first; a claim without a game changes nothing.
  assert.deepEqual(FinUi.withClaim([other], sent).map((c) => c.game_id), [GAME, B]);
  assert.equal(FinUi.withClaim(list, { state: 'landed' }), list);
  assert.equal(FinUi.withClaim(list, null), list);
  assert.deepEqual(FinUi.withClaim(null, sent), [sent]);
  // Some fields only (a finished claim job): its saved claim changes, nothing is added.
  const patched = FinUi.patchClaim(list, GAME, { state: 'landed', number: 4, message: landed.message, replay_cid: undefined });
  assert.deepEqual([patched[0].state, patched[0].title, patched[0].note, patched[0].can_retry], ['landed', 'Gauntlet Run', '', false]);
  assert.equal(FinUi.claimRow(patched[0]).onItsWay, false);
  assert.equal(FinUi.patchClaim([other], GAME, { state: 'landed' }).length, 1, 'no row of its own: none is made up');
  const tried = FinUi.patchClaim([{ game_id: GAME, title: 'Gauntlet Run', state: '', can_retry: true, message: 'Busy.' }], GAME,
    { state: 'sent', number: 4, message: 'Verified. Your Finisher NFT #4 is on its way: see Logos Pioneers → Collections.', can_retry: false });
  const row = FinUi.claimRow(tried[0]);
  assert.deepEqual([row.onItsWay, row.canRetry, row.line], [true, false, 'Verified. Finisher NFT #4 is on its way.']);
});
