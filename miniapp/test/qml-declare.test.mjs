// Qt's engine warns "Variable X is used before its declaration" for a top-level var that code
// above it names (even inside a function). Basecamp's log showed six of these in 0.9.0; this
// keeps every top-level var of the app's .mjs files declared above its first use.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const QML = fileURLToPath(new URL('../basecamp/qml/', import.meta.url));

/** The file with comments and string contents blanked, line breaks kept. */
function codeOnly(src) {
  let out = '';
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    const n = src[i + 1];
    if (c === '/' && n === '/') { while (i < src.length && src[i] !== '\n') i++; continue; }
    if (c === '/' && n === '*') {
      i += 2;
      while (i < src.length && !(src[i] === '*' && src[i + 1] === '/')) { if (src[i] === '\n') out += '\n'; i++; }
      i += 2;
      continue;
    }
    if (c === '"' || c === "'" || c === '`') {
      out += c; i++;
      while (i < src.length && src[i] !== c) { if (src[i] === '\\') i++; else if (src[i] === '\n') out += '\n'; i++; }
      out += c; i++;
      continue;
    }
    out += c; i++;
  }
  return out;
}

export function usedBeforeDeclared(src) {
  const lines = codeOnly(src).split('\n');
  const found = [];
  lines.forEach((line, at) => {
    const m = /^(?:export\s+)?var\s+([A-Za-z_$][\w$]*)/.exec(line);
    if (!m) return;
    const word = new RegExp(`(^|[^\\w$.])${m[1].replace(/\$/g, '\\$')}(?![\\w$])`);
    for (let k = 0; k < at; k++) {
      if (word.test(lines[k])) { found.push(`${m[1]} used on line ${k + 1}, declared on line ${at + 1}`); break; }
    }
  });
  return found;
}

test('the check finds a var named above its declaration, and not one named in a comment or string', () => {
  assert.deepEqual(usedBeforeDeclared('function f() { return A }\nvar A = 1\n'), ['A used on line 1, declared on line 2']);
  assert.deepEqual(usedBeforeDeclared('// A here\nvar s = "A"\nvar A = 1\nfunction f() { return A }\n'), []);
  assert.deepEqual(usedBeforeDeclared('var B = o.A\nvar A = 1\n'), []);
});

test("every top-level var in the app's .mjs files is declared above its first use", () => {
  const files = readdirSync(QML).filter((f) => f.endsWith('.mjs'));
  assert.ok(files.includes('pioneers_ui.mjs') && files.includes('finisher_ui.mjs') && files.includes('StubModule.mjs'));
  const problems = [];
  for (const f of files) {
    for (const p of usedBeforeDeclared(readFileSync(join(QML, f), 'utf8'))) problems.push(`${f}: ${p}`);
  }
  assert.deepEqual(problems, []);
});
