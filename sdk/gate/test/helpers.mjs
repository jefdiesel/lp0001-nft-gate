// SPDX-License-Identifier: MIT OR Apache-2.0
// Test helpers (node only): a virtual clock that runs timers in time order, and a members gate
// wired to a practice wallet whose calls the test can read.

import * as Gate from '../gate.mjs';
import * as Stub from '../stub.mjs';

export const APP = 'my_club_ui';
export const PURPOSE = "Open the members' lounge";

/** A virtual clock: later(f, ms) queues f; run() takes jobs in time order. */
export function clock(start = 1767000000000) {
  let t = start;
  let seq = 0;
  const q = [];
  return {
    now: () => t,
    later: (f, ms) => { q.push({ at: t + Math.max(0, Number(ms) || 0), seq: seq++, f }); },
    pending: () => q.length,
    /** Run jobs until `until()` is true, the queue is empty, or `limitMs` of virtual time pass. */
    run(until, limitMs = 15 * 60 * 1000) {
      const end = t + limitMs;
      for (;;) {
        if (until && until()) return true;
        if (!q.length) break;
        let k = 0;
        for (let j = 1; j < q.length; j++) {
          if (q[j].at < q[k].at || (q[j].at === q[k].at && q[j].seq < q[k].seq)) k = j;
        }
        if (q[k].at > end) break;
        const job = q.splice(k, 1)[0];
        t = Math.max(t, job.at);
        job.f();
      }
      if (until) return until();
      return true;
    },
    /** Let `ms` of virtual time pass, running what falls due. */
    advance(ms) {
      const end = t + ms;
      this.run(null, ms);
      t = Math.max(t, end);
    },
  };
}

/**
 * A gate on a practice wallet given as Basecamp's bridge and the app's backend (the same
 * code path as for real), with every event recorded.
 */
export function walletGate(scenario, extra = {}) {
  const c = extra.clock || clock();
  const stub = extra.stub || Stub.create({ scenario, app: extra.stubApp || APP, later: c.later, now: c.now });
  const ev = { passed: [], failed: [], ended: [], states: [], progress: [] };
  const opts = {
    app: APP,
    purpose: PURPOSE,
    ttl: '1h',
    bridge: stub.bridge,
    backend: stub.backend,
    later: c.later,
    now: c.now,
    pollMs: 250,
    changed: (g) => { if (ev.states[ev.states.length - 1] !== g.state) ev.states.push(g.state); },
    onPassed: (p) => ev.passed.push(p),
    onFailed: (e) => ev.failed.push(e),
    onEnded: (e) => ev.ended.push(e),
    ...extra.options,
  };
  const g = Gate.create(opts);
  return { g, c, stub, ev };
}

/** prove() with handlers that record progress, then run until it ends. */
export function proveAndWait(t, options = {}) {
  let ended = false;
  const handlers = {
    progress: (p) => t.ev.progress.push(p),
    done: () => { ended = true; },
    failed: () => { ended = true; },
  };
  const started = t.g.prove(options, handlers);
  t.c.run(() => ended);
  return started;
}

export function checkAndWait(t) {
  let out = null;
  t.g.check((w) => { out = w; });
  t.c.run(() => out !== null);
  return out;
}

/** The JSON request bodies the wallet received. */
export function requestBodies(stub) {
  return stub.log.calls.filter((x) => x.method === 'request_membership_proof').map((x) => JSON.parse(x.args[0]));
}
