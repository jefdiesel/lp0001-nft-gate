// SPDX-License-Identifier: MIT OR Apache-2.0
// Runs Main.qml's own functions in node, without a Qt runner: the root-level `function` blocks and
// the root's single-line (and `{ … }`) properties are lifted from the file unchanged into a vm
// context, with a fake module bridge a test answers by hand.
import vm from 'node:vm';
import { readFileSync } from 'node:fs';

import * as ColUi from '../basecamp/qml/collections_ui.mjs';
import * as Ui from '../basecamp/qml/pioneers_ui.mjs';
import * as SDK from '../basecamp/qml/NamesWalletSDK.mjs';
import * as Verify from '../basecamp/qml/verify.mjs';
import * as Networks from '../basecamp/qml/networks.mjs';
import * as FinUi from '../basecamp/qml/finisher_ui.mjs';
import * as MintUi from '../basecamp/qml/mint_ui.mjs';
import * as ShareUi from '../basecamp/qml/share_ui.mjs';
import * as SendUi from '../basecamp/qml/send_ui.mjs';
import * as PortUi from '../basecamp/qml/portraits_ui.mjs';
import * as PicAnim from '../basecamp/qml/picture_anim.mjs';

export function loadMain(props = {}) {
  const lines = readFileSync(new URL('../basecamp/qml/Main.qml', import.meta.url), 'utf8').split('\n');
  const calls = [];
  const timers = [];
  const clock = { now: 1_800_000_000_000 };
  class FakeDate extends Date {
    static now() { return clock.now; }
  }
  const ctx = {
    ColUi, Ui, SDK, Verify, Networks, FinUi, MintUi, SendUi, ShareUi, PortUi, PicAnim, console, Date: FakeDate,
    Qt: { callLater: (fn) => fn(), resolvedUrl: (u) => u },
    oneShotTimer: {
      createObject: (parent, o) => ({ thenFn: null, start() { timers.push({ ms: o.interval, fire: () => this.thenFn() }); } }),
    },
  };
  ctx.root = ctx;
  ctx.width = 1180;
  vm.createContext(ctx);

  const functions = [];
  for (let i = 0; i < lines.length; i++) {
    if (/^ {4}function /.test(lines[i])) {
      const from = i;
      while (lines[i] !== '    }' && !(i === from && /\}\s*$/.test(lines[i]))) i++;
      functions.push(lines.slice(from, i + 1).join('\n'));
      continue;
    }
    const p = /^ {4}(readonly )?property \w+ (\w+): (.*)$/.exec(lines[i]);
    if (!p || p[2] === 'look') continue;
    if (!p[1]) {
      ctx[p[2]] = vm.runInContext(`(${p[3].replace(/\/\/.*$/, '')})`, ctx);
      continue;
    }
    // A binding: worked out again on every read.
    let expr = p[3];
    const from = i;
    if (expr === '{') {
      while (lines[i] !== '    }') i++;
      expr = `(function() ${['{', ...lines.slice(from + 1, i + 1)].join('\n')})()`;
    } else {
      while (/^ {8,}\S|^ {4}[})]/.test(lines[i + 1] || '')) expr += '\n' + lines[++i];
    }
    Object.defineProperty(ctx, p[2], { configurable: true, enumerable: true, get: () => vm.runInContext(`(${expr})`, ctx) });
  }
  vm.runInContext(functions.join('\n'), ctx);

  // The bridge: calls wait in `calls` until the test answers them.
  ctx.callModule = (module, method, args, cb, ms) => {
    calls.push({ module, method, args, ms, reply: (v) => cb(typeof v === 'string' ? v : JSON.stringify(v)) });
    return true;
  };
  for (const k of Object.keys(props)) {
    Object.defineProperty(ctx, k, { configurable: true, enumerable: true, writable: true, value: props[k] });
  }
  return {
    main: ctx,
    calls,
    timers,
    clock,
    /** Takes the oldest waiting call of `method` (and its first argument, when given). */
    take(method, arg0) {
      const at = calls.findIndex((c) => c.method === method && (arg0 === undefined || c.args[0] === arg0));
      if (at < 0) throw new Error(`no waiting ${method} call; waiting: ${calls.map((c) => c.method).join(', ')}`);
      return calls.splice(at, 1)[0];
    },
    waiting: (method) => calls.filter((c) => c.method === method).length,
    fireTimers() {
      for (const t of timers.splice(0)) { clock.now += t.ms; t.fire(); }
    },
  };
}
