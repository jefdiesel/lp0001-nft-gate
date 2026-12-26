#!/usr/bin/env node
// SPDX-License-Identifier: MIT OR Apache-2.0
// Qt-safety lint for the members gate package: every .mjs and .qml file in sdk/gate/ (not the
// node-only test/ and tools/ folders) must run in Basecamp's Qt 6.9 JavaScript engine.
// Comments, strings, template text and regular expressions are blanked before matching, so
// words like "..." in a sentence don't count.
//
//   node sdk/gate/tools/lint.mjs     prints each problem; exits 1 if there is any

import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const RESERVED = [
  // ECMAScript keywords and strict-mode reserved words
  'break', 'case', 'catch', 'class', 'const', 'continue', 'debugger', 'default', 'delete', 'do', 'else',
  'enum', 'export', 'extends', 'false', 'finally', 'for', 'function', 'if', 'import', 'in', 'instanceof',
  'new', 'null', 'return', 'super', 'switch', 'this', 'throw', 'true', 'try', 'typeof', 'var', 'void',
  'while', 'with', 'yield', 'let', 'static', 'implements', 'interface', 'package', 'private', 'protected',
  'public', 'await',
  // Java reserved words, refused by older Qt engines
  'abstract', 'boolean', 'byte', 'char', 'double', 'final', 'float', 'goto', 'int', 'long', 'native',
  'short', 'synchronized', 'throws', 'transient', 'volatile',
];
const JAVA_DECL = /\b(?:function|var|let|const)\s+(?:abstract|boolean|byte|char|double|final|float|goto|int|long|native|short|synchronized|throws|transient|volatile|package)\b/;

/** Each rule: [name, test(code) -> true when broken, words]. */
export const RULES = [
  ['optional-chaining', (c) => /\?\.(?!\d)/.test(c), 'no ?. (optional chaining)'],
  ['nullish', (c) => /\?\?/.test(c), 'no ?? (nullish coalescing)'],
  ['arrow', (c) => /=>/.test(c), 'no arrow functions'],
  ['spread', (c) => /\.\.\./.test(c), 'no spread or rest (...)'],
  ['generator', (c) => /\bfunction\s*\*|\byield\b/.test(c), 'no generators (they crash Qt 6.9\'s collector)'],
  ['async', (c) => /\basync\b|\bawait\b/.test(c), 'no async or await'],
  ['bigint', (c) => /\bBigInt\b|\b\d+n\b/.test(c), 'no BigInt (a 0n literal kills the whole module)'],
  ['reserved-after-dot', (c) => new RegExp('\\.\\s*(?:' + RESERVED.join('|') + ')\\b').test(c), 'no reserved word after a dot'],
  ['java-reserved-name', (c) => JAVA_DECL.test(c), 'no Java reserved word as a name'],
  ['web-only', (c) => /\bTextEncoder\b|\bTextDecoder\b|crypto\.subtle|getRandomValues|\batob\b|\bbtoa\b/.test(c), 'no browser-only APIs'],
  ['re-export', (c) => /\bexport\s+\*|\bexport\s*\{[^}]*\}\s*from\b|\bexport\s+default\b/.test(c), 'no re-exports or default exports'],
  ['sort', (c) => /\.sort\s*\(/.test(c), 'no Array sort (unstable in Qt; a boolean comparator breaks it)'],
  ['math-random', (c) => /\bMath\.random\b/.test(c), 'no Math.random (nonces come from the app\'s backend)'],
];

// Reviewed exceptions in the two files copied unchanged from miniapp/basecamp/qml/:
// wallet-sdk.mjs sorts the wallet list with a numeric comparator (walletRows, never used by
// gate.mjs); verify.mjs's createNonceGenerator mixes Math.random (never used by gate.mjs).
export const ALLOWED = {
  'wallet-sdk.mjs': { sort: 1 },
  'verify.mjs': { 'math-random': 1 },
};

/** Source text with comments removed and literal contents blanked. */
export function strip(src) {
  let out = '';
  let i = 0;
  let last = '';      // last significant character written
  let word = '';      // last identifier written
  const n = src.length;
  const isId = (ch) => /[A-Za-z0-9_$]/.test(ch);
  const regexMayStart = () => last === '' || '(,=:[!&|?{};+-*%<>~^'.includes(last) ||
    ['return', 'typeof', 'case', 'in', 'of', 'delete', 'void', 'throw', 'new', 'else', 'do'].includes(word) && isId(last);
  while (i < n) {
    const c = src[i];
    const d = src[i + 1];
    if (c === '/' && d === '/') {
      while (i < n && src[i] !== '\n') i++;
      continue;
    }
    if (c === '/' && d === '*') {
      i += 2;
      while (i < n && !(src[i] === '*' && src[i + 1] === '/')) { if (src[i] === '\n') out += '\n'; i++; }
      i += 2;
      continue;
    }
    if (c === '"' || c === "'" || c === '`') {
      i++;
      while (i < n && src[i] !== c) { if (src[i] === '\\') i++; else if (src[i] === '\n') out += '\n'; i++; }
      i++;
      out += c + c;
      last = c;
      word = '';
      continue;
    }
    if (c === '/' && regexMayStart()) {
      i++;
      let inClass = false;
      while (i < n && src[i] !== '\n') {
        if (src[i] === '\\') { i += 2; continue; }
        if (src[i] === '[') inClass = true;
        else if (src[i] === ']') inClass = false;
        else if (src[i] === '/' && !inClass) break;
        i++;
      }
      i++;
      while (i < n && /[a-z]/.test(src[i])) i++;
      out += '/re/';
      last = '/';
      word = '';
      continue;
    }
    out += c;
    if (!/\s/.test(c)) {
      if (isId(c)) word = isId(last) ? word + c : c;
      else word = '';
      last = c;
    }
    i++;
  }
  return out;
}

/** Problems in one file's text: [{file, rule, line, words}]. */
export function lintSource(file, src) {
  const code = strip(src);
  const allowed = ALLOWED[file] || {};
  const problems = [];
  for (const [rule, broken, words] of RULES) {
    if (!broken(code)) continue;
    const lines = code.split('\n');
    const hits = [];
    lines.forEach((l, k) => { if (broken(l)) hits.push(k + 1); });
    if (allowed[rule] && hits.length <= allowed[rule]) continue;
    problems.push({ file, rule, line: hits.length ? hits[0] : 0, words });
  }
  return problems;
}

/** The files the lint covers: sdk/gate/*.mjs and *.qml. */
export function runtimeFiles(dir = fileURLToPath(new URL('..', import.meta.url))) {
  return readdirSync(dir)
    .filter((f) => /\.(mjs|qml)$/.test(f) && statSync(join(dir, f)).isFile())
    .map((f) => ({ name: f, path: join(dir, f) }));
}

export function lintAll(dir) {
  const files = runtimeFiles(dir);
  const problems = [];
  for (const f of files) problems.push(...lintSource(f.name, readFileSync(f.path, 'utf8')));
  return { files: files.map((f) => f.name), problems };
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const { files, problems } = lintAll();
  for (const p of problems) console.error(`${p.file}:${p.line}: ${p.words} [${p.rule}]`);
  if (problems.length) process.exit(1);
  console.log(`Qt-safety lint: ${files.length} files clean (${files.join(', ')})`);
}
