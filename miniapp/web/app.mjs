// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers, the static page. Static files only: no server of ours, no Worker. Reads go
// from the browser straight to the LEZ RPC the user names (which must allow the page's origin;
// a local sequencer may need a CORS-allowing proxy of the user's own).
import { b58decode32, unhex } from '../../js/gate-verify/src/core.mjs';
import { createMembershipClient } from '../../js/wallet-shim/src/membership.mjs';
import {
  DEFAULT_SUBMISSION_ID, buildOnchainRequest,
  describeVerdict, progressLine, PendingGuard, withPendingGuard, NonceStore,
  verifyOffchainOnce, verifyGatedAction, newNonce, parseProofObject,
} from './logic.mjs';

const $ = (id) => document.getElementById(id);
const enc = new TextEncoder();
const pending = new PendingGuard();
const usedNonces = new NonceStore();

function parseBytes32(s) {
  const t = String(s).trim().replace(/^0x/, '');
  if (/^[0-9a-fA-F]{64}$/.test(t)) return unhex(t);
  return b58decode32(s);
}

function config() {
  const c = JSON.parse($('config').value || '{}');
  if (!c.gate || !c.nft_program || !c.collection || !c.zone_id) throw new Error('paste the deployment config first');
  return {
    raw: c,
    pinned: { gate: b58decode32(c.gate), nftProgram: b58decode32(c.nft_program), collection: parseBytes32(c.collection), zoneId: unhex(c.zone_id) },
  };
}

function elem(tag, text) {
  const node = document.createElement(tag);
  node.textContent = String(text);
  return node;
}

/** Renders a list of lines (each an array of strings or DOM nodes) using textContent/createTextNode only. */
function showLines(el, lines, ok) {
  el.hidden = false;
  el.className = `result ${ok ? 'ok' : 'bad'}`;
  const nodes = [];
  lines.forEach((parts, idx) => {
    if (idx > 0) nodes.push(document.createElement('br'));
    for (const part of parts) {
      nodes.push(typeof part === 'string' ? document.createTextNode(part) : part);
    }
  });
  el.replaceChildren(...nodes);
}

function showText(el, text, ok) {
  showLines(el, [[String(text)]], ok);
}

/** In Basecamp, the wallet module; in a plain browser there is none. */
function walletTransport() {
  const logos = globalThis.logos;
  if (!logos?.callModuleAsync) return null;
  return { call: (method, ...args) => new Promise((ok) => logos.callModuleAsync('names', method, args, ok)) };
}

async function request(onchain) {
  const btn = onchain ? $('btn-on') : $('btn-off');
  btn.disabled = true;
  $('progress').textContent = 'Preparing…';
  try {
    const { raw } = config();
    const transport = walletTransport();
    if (!transport) throw new Error('No wallet here: open this app in Basecamp with the Names Wallet, or paste a proof object below.');
    const key = onchain ? 'onchain' : 'offchain';
    await withPendingGuard(pending, key, async (release) => {
      const nonce = newNonce();
      if (!onchain) $('nonce').value = nonce;
      const mp = createMembershipClient(transport, { isVisible: () => document.visibilityState === 'visible' });
      const { requestId } = await mp.requestMembershipProof({
        program: raw.nft_program,
        collection: raw.collection,
        purpose: $('purpose').value,
        nonce,
        ttl: 3_600_000,
        ...(onchain ? { onchain: buildOnchainRequest(raw) } : {}),
      });
      const started = Date.now();
      mp.onProofStatus(requestId, (s) => {
        $('progress').textContent = progressLine(s, Math.floor((Date.now() - started) / 1000));
        if (s.status === 'ready') {
          $('proof').value = JSON.stringify(s.proof, null, 1);
          if (s.proof.act_tx_hash) $('acttx').value = s.proof.act_tx_hash;
        }
        if (s.status === 'ready' || s.status === 'failed') { release(); btn.disabled = false; }
      });
    });
  } catch (e) {
    $('progress').textContent = `Not done: ${e.message}`;
    btn.disabled = false;
  }
}

async function verifyHere() {
  const btn = $('btn-verify');
  btn.disabled = true;
  showText($('verdict'), 'Checking…', true);
  try {
    const { pinned, raw } = config();
    const proof = parseProofObject($('proof').value);
    const rpcUrl = $('rpc').value.trim();
    const { reused, verdict: v } = await verifyOffchainOnce({
      rpcUrl,
      pinned,
      proof,
      callerIdentity: enc.encode($('caller').value),
      purpose: enc.encode($('purpose').value),
      nonceHex: $('nonce').value.trim(),
      nonces: usedNonces,
    });
    if (reused) {
      showLines($('verdict'), [
        [elem('strong', `Refused: ${v.name}`)],
        [v.error],
      ], false);
      return;
    }
    const d = describeVerdict(v, { collectionName: raw.collection_name ?? raw.collection, rpc: rpcUrl });
    showLines($('verdict'), [
      [elem('strong', d.headline)],
      [`Establishes: ${d.establishes}`],
      [`Does not reveal: ${d.doesNotReveal}`],
      [elem('small', d.trust)],
    ], d.ok);
  } catch (e) {
    showText($('verdict'), `Could not check: ${e.message}`, false);
  } finally {
    btn.disabled = false;
  }
}

async function gated() {
  const btn = $('btn-gated');
  btn.disabled = true;
  showText($('gated'), 'Reading…', true);
  try {
    const { pinned, raw } = config();
    const rpc = $('rpc').value.trim();
    const indexer = $('indexer')?.value.trim() || undefined;
    const txHashText = $('acttx').value.trim();
    if (!raw.consumer) throw new Error('deployment config is missing consumer');
    const submissionIdHex = raw.submission_id && String(raw.submission_id).trim() !== ''
      ? String(raw.submission_id).trim()
      : DEFAULT_SUBMISSION_ID;
    const res = await verifyGatedAction({
      rpcUrl: rpc,
      eventsUrl: indexer,
      pinned,
      consumer: b58decode32(raw.consumer),
      submissionIdHex,
      txHashHex: txHashText,
    });
    const v = res.verdict;
    const gatedActor = v.gated?.actor ?? res.act.actor;
    const lines = [
      [elem('strong', 'Gated action'), ' by ', elem('code', gatedActor), ` in block ${res.act.blockId}`],
      ['submission ', elem('code', submissionIdHex), ', pass ', elem('code', res.act.slot)],
      ['Sequencer receipt: ', elem('strong', res.applied ? 'applied (success: true)' : 'reverted / missing')],
      ["Same pass checked in this page's code: ", elem('strong', v.name)],
    ];
    if (v.note) {
      lines.push([elem('small', v.note)]);
    } else if (res.usedIndexer) {
      lines.push([elem('small', `Acting account and nonce read from indexer ${indexer} and cross-checked with sequencer ${rpc}.`)]);
    }
    lines.push([elem('small', `Read from ${rpc}, trusted for this answer.`)]);
    showLines($('gated'), lines, v.name === 'OK');
  } catch (e) {
    showText($('gated'), `Could not read it: ${e.message}`, false);
  } finally {
    btn.disabled = false;
  }
}

$('btn-off').onclick = () => request(false);
$('btn-on').onclick = () => request(true);
$('btn-verify').onclick = verifyHere;
$('btn-gated').onclick = gated;
$('config').oninput = () => {
  try {
    const parsed = JSON.parse($('config').value);
    $('collname').textContent = parsed.collection_name ?? parsed.collection ?? 'from the config';
  } catch { /* typing */ }
};
