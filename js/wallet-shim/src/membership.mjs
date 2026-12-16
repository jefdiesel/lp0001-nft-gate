// SPDX-License-Identifier: MIT OR Apache-2.0
// The `membership-proof` capability, dApp side (spec §4.1), over the Names Wallet provider module.
//
// Canonical wire protocol (Names Wallet `provider_proof.rs` + `PROVIDER-SDK.md`):
//   const mp = createMembershipClient(transport)
//   const { requestId } = await mp.requestMembershipProof({ program, collection, purpose, nonce, ttl, onchain })
//   const stop = mp.onProofStatus(requestId, (status) => render(status))
//
// `transport.call(method, ...args)` calls the wallet's module and resolves to its JSON reply
// (unwrapped up to 2 JSON-string levels): {"success": bool, "value": …, "error": …, "busy"?: true}.
// In Basecamp QML that is `logos.callModuleAsync("names", method, args, cb)`.
//
// Privacy rule enforced here as well as in the wallet: a result carries only the proof object
// {gate, slot, not_before, expires_at, tx_hash} (and optional act_tx_hash for on-chain use).
// Any other field (an account, a balance, a holding, an alias, a commitment, a nullifier) is
// dropped and reported, never handed to the app.

export const METHODS = Object.freeze({
  request: 'request_membership_proof',
  status: 'membership_proof_status',
  cancel: 'cancel_membership_proof',
});

/** The statuses the dApp sees (spec §4.1). */
export const STATUS = Object.freeze([
  'awaiting-approval', 'checking', 'proving', 'sending', 'waiting-for-block', 'ready', 'failed',
]);

/** The wallet's error codes (spec §4.5) and their plain messages. */
export const ERRORS = Object.freeze({
  NOT_A_MEMBER: "This wallet holds no NFT of that collection, so there is nothing to prove.",
  FEE_RESERVE: 'The account paying the fee does not hold the fee reserve.',
  ACCOUNT_BUSY: 'Your account changed while proving; try again.',
  OUT_OF_WINDOW: 'The proof landed too late for its validity window; prove again.',
  PROVER_OUT_OF_MEMORY: 'This computer does not have enough memory to make the proof.',
  RPC_UNREACHABLE: "Could not reach the chain's RPC.",
  GATE_NOT_PINNED: 'The gate or NFT program on chain is not the pinned, immutable one.',
  UNEXPECTED_OUTCOME: 'The proof would have done something other than write one pass; it was stopped.',
  REJECTED: 'You declined the request.',
  EXPIRED: 'Nobody answered the request in time.',
  CANCELLED: 'The request was withdrawn.',
});

export const MAX_PURPOSE = 120;

const PROOF_FIELDS = ['gate', 'slot', 'not_before', 'expires_at', 'tx_hash', 'act_tx_hash'];
const B58_ALPHABET = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
const HEX32 = /^[0-9a-f]{64}$/;
const HEX32_ANY = /^[0-9a-fA-F]{64}$/;
const MAX_TTL_MS = 86_400_000;
const CONTROL_CHAR = /[\x00-\x1f\x7f-\x9f]/;

/** Returns true iff `s` is a non-empty base58 string that decodes within 32 bytes (no >256-bit overflow). */
export function isValidB58AccountId(s) {
  if (typeof s !== 'string') return false;
  if (s.length < 32 || s.length > 44) return false;
  let n = 0n;
  for (const c of s) {
    const d = B58_ALPHABET.indexOf(c);
    if (d < 0) return false;
    n = n * 58n + BigInt(d);
    if (n >= 1n << 256n) return false;
  }
  return true;
}

/** Validates a request before it reaches the wallet; throws with a plain message. */
export function validateRequest(request) {
  // The wallet fills the audience from who the provider says is calling, and picks the
  // holding and context itself. A dApp that supplies any of these is a caller error:
  // refuse it plainly instead of silently dropping the field (spec §2.4, §4.2).
  const wallet_owned = ['audience', 'callerIdentity', 'caller_identity', 'account', 'actor', 'context'];
  const injected = Object.keys(request ?? {}).find((k) => wallet_owned.includes(k));
  if (injected) throw new Error(`${injected}: the wallet sets the audience, account and context itself`);
  const { program, collection, purpose, nonce, ttl, onchain } = request ?? {};
  if (!isValidB58AccountId(program)) throw new Error('program: an NFT program id in base58 (32 bytes)');
  if (!isValidB58AccountId(collection)) throw new Error('collection: an account id in base58 (32 bytes)');
  if (typeof purpose !== 'string') throw new Error(`purpose: 1 to ${MAX_PURPOSE} characters`);
  const purposeLen = [...purpose].length;
  if (purposeLen === 0 || purposeLen > MAX_PURPOSE || CONTROL_CHAR.test(purpose)) {
    throw new Error(`purpose: 1 to ${MAX_PURPOSE} characters with no control characters`);
  }
  if (typeof nonce !== 'string' || !HEX32.test(nonce)) throw new Error('nonce: 32 random bytes as 64 lower-case hex');
  if (!Number.isInteger(ttl) || ttl <= 0 || ttl > MAX_TTL_MS) throw new Error('ttl: milliseconds, at most 24 hours');
  let normalizedOnchain;
  if (onchain !== undefined) {
    if (!onchain || typeof onchain !== 'object' || Array.isArray(onchain) || !isValidB58AccountId(onchain.consumer)) {
      throw new Error('onchain.consumer: a program id in base58 (32 bytes)');
    }
    if (typeof onchain.submission_id !== 'string' || !HEX32_ANY.test(onchain.submission_id)) {
      throw new Error('onchain.submission_id: 32 bytes as 64 hex characters');
    }
    const extra = Object.keys(onchain).filter((k) => k !== 'consumer' && k !== 'submission_id');
    if (extra.length) throw new Error(`onchain: unknown field ${extra[0]} (the acting account is chosen in the wallet)`);
    normalizedOnchain = { consumer: onchain.consumer, submission_id: onchain.submission_id.toLowerCase() };
  }
  // There is deliberately no field for an account, an audience or a context: the wallet picks
  // the holding, fills the audience from who is calling, and builds the context itself.
  return { program, collection, purpose, nonce, ttl, ...(normalizedOnchain ? { onchain: normalizedOnchain } : {}) };
}

/** Keeps only the proof object's fields; reports anything else. */
export function sanitizeProof(value) {
  const proof = {};
  const dropped = [];
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    return { proof, dropped };
  }
  for (const [k, v] of Object.entries(value)) {
    if (PROOF_FIELDS.includes(k)) proof[k] = v;
    else dropped.push(k);
  }
  return { proof, dropped };
}

function isCompleteProof(p) {
  if (!p || typeof p !== 'object') return false;
  if (!isValidB58AccountId(p.gate)) return false;
  if (typeof p.slot !== 'string' || !HEX32.test(p.slot)) return false;
  if (!Number.isSafeInteger(p.not_before) || p.not_before < 0) return false;
  if (!Number.isSafeInteger(p.expires_at) || p.expires_at <= p.not_before) return false;
  if (typeof p.tx_hash !== 'string' || !HEX32.test(p.tx_hash)) return false;
  if (p.act_tx_hash !== undefined && (typeof p.act_tx_hash !== 'string' || !HEX32.test(p.act_tx_hash))) {
    return false;
  }
  return true;
}

/**
 * Maps a Names Wallet `app_view()` record onto the dApp status (spec §4.1):
 *   { request, kind, state, collection, status: { state, elapsed_seconds?, proof?, code?, plain_message? }, created, expires }
 */
export function toStatus(record) {
  if (!record || typeof record !== 'object') {
    return { status: 'failed', code: 'UNEXPECTED_OUTCOME', plainMessage: 'missing wallet status record' };
  }
  const topState = record.state;
  const nested = record.status && typeof record.status === 'object' ? record.status : null;
  const nestedState = nested?.state;

  // Terminal non-error outcomes (checked at top-level or nested status.state).
  if (topState === 'rejected' || nestedState === 'rejected') {
    return { status: 'failed', code: 'REJECTED', plainMessage: ERRORS.REJECTED };
  }
  if (topState === 'expired' || nestedState === 'expired') {
    return { status: 'failed', code: 'EXPIRED', plainMessage: ERRORS.EXPIRED };
  }
  if (topState === 'cancelled' || nestedState === 'cancelled') {
    return { status: 'failed', code: 'CANCELLED', plainMessage: ERRORS.CANCELLED };
  }

  // Failed outcome: read code & plain_message from nested status.
  if (topState === 'failed' || nestedState === 'failed') {
    const code = nested?.code;
    const c = ERRORS[code] ? code : 'UNEXPECTED_OUTCOME';
    const plainMessage = typeof nested?.plain_message === 'string' && nested.plain_message.length > 0
      ? nested.plain_message
      : ERRORS[c];
    return { status: 'failed', code: c, plainMessage };
  }

  // Done / ready: read proof from nested status.proof and verify all required fields exist.
  if (topState === 'done' || nestedState === 'ready') {
    const { proof: p, dropped } = sanitizeProof(nested?.proof);
    if (!isCompleteProof(p)) {
      return {
        status: 'failed',
        code: 'UNEXPECTED_OUTCOME',
        plainMessage: 'The wallet reported ready with a missing or incomplete proof.',
      };
    }
    return { status: 'ready', proof: p, ...(dropped.length ? { dropped } : {}) };
  }

  // Active states: top-level 'pending' or 'approved', with nested status.state phase.
  if (topState === 'pending' || topState === 'approved') {
    switch (nestedState) {
      case 'awaiting-approval': return { status: 'awaiting-approval' };
      case 'checking': return { status: 'checking' };
      case 'proving': return {
        status: 'proving',
        elapsedSeconds: typeof nested?.elapsed_seconds === 'number' ? nested.elapsed_seconds : 0,
      };
      case 'sending': return { status: 'sending' };
      case 'waiting-for-block': return { status: 'waiting-for-block' };
      case undefined: return { status: topState === 'pending' ? 'awaiting-approval' : 'checking' };
      default: return { status: 'failed', code: 'UNEXPECTED_OUTCOME', plainMessage: `unknown status ${nestedState}` };
    }
  }

  return { status: 'failed', code: 'UNEXPECTED_OUTCOME', plainMessage: `unknown state ${topState}` };
}

/** Unwraps a JSON string reply up to 2 levels (matching NamesWalletSDK). */
export function parseWalletReply(raw) {
  let v = raw;
  for (let depth = 0; depth < 2 && typeof v === 'string'; depth++) {
    v = JSON.parse(v);
  }
  if (!v || typeof v !== 'object') throw new Error('unexpected wallet reply');
  return v;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * A client over a transport. Options:
 * - `retries`: retries on `busy` (default 6)
 * - `backoffMs`: initial busy backoff in ms (500, doubling)
 * - `intervalMs`: ms between status polls (5000)
 * - `maxPollErrors`: consecutive transient status poll errors tolerated before failing (default 5)
 * - `isVisible()`: status is read only while the app is open and in front (default: always)
 */
export function createMembershipClient(transport, opts = {}) {
  const retries = opts.retries ?? 6;
  const backoffMs = opts.backoffMs ?? 500;
  const intervalMs = opts.intervalMs ?? 5000;
  const maxPollErrors = opts.maxPollErrors ?? 5;
  const isVisible = opts.isVisible ?? (() => true);

  async function call(method, ...args) {
    for (let attempt = 0; ; attempt++) {
      const reply = parseWalletReply(await transport.call(method, ...args));
      // busy: nothing happened, retry (the Names Wallet's rule: every app must retry on busy)
      if (reply.busy && attempt < retries) { await sleep(backoffMs * 2 ** attempt); continue; }
      if (!reply.success) throw new Error(reply.error ?? `${method} failed`);
      return reply.value;
    }
  }

  return {
    async requestMembershipProof(request) {
      const body = validateRequest(request);
      const value = await call(METHODS.request, JSON.stringify(body));
      if (!value || typeof value.request !== 'string') throw new Error('the wallet returned no request id');
      return { requestId: value.request };
    },
    async status(requestId) {
      return toStatus(await call(METHODS.status, requestId));
    },
    async cancel(requestId) {
      return toStatus(await call(METHODS.cancel, requestId));
    },
    /** Calls `cb(status)` on every change until ready or failed; returns stop(). */
    onProofStatus(requestId, cb) {
      let stopped = false;
      let last = '';
      let consecutiveErrors = 0;
      let timer = null;
      let wakeSleep = null;

      const waitInterval = () => new Promise((resolve) => {
        if (stopped) { resolve(); return; }
        wakeSleep = resolve;
        timer = setTimeout(() => {
          timer = null;
          wakeSleep = null;
          resolve();
        }, intervalMs);
      });

      (async () => {
        while (!stopped) {
          if (isVisible()) {
            let s = null;
            try {
              s = await this.status(requestId);
              consecutiveErrors = 0;
            } catch (e) {
              if (stopped) return;
              consecutiveErrors += 1;
              if (consecutiveErrors > maxPollErrors) {
                s = { status: 'failed', code: 'RPC_UNREACHABLE', plainMessage: String(e?.message ?? e) };
              }
            }
            if (stopped) return;
            if (s !== null) {
              const key = JSON.stringify(s);
              if (key !== last) { last = key; cb(s); }
              if (s.status === 'ready' || s.status === 'failed') return;
            }
          }
          await waitInterval();
        }
      })();

      return () => {
        stopped = true;
        if (timer !== null) { clearTimeout(timer); timer = null; }
        if (wakeSleep !== null) { const r = wakeSleep; wakeSleep = null; r(); }
      };
    },
  };
}
