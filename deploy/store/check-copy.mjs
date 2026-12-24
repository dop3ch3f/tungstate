#!/usr/bin/env node
/**
 * Asserts every store text field is inside its character limit.
 * Both consoles reject on paste, which is a slow way to find out — so check here.
 *
 *   node deploy/store/check-copy.mjs
 */

import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const COPY = join(dirname(fileURLToPath(import.meta.url)), 'copy');
const HEADING = /^##\s+(\w+)\s+\(max\s+(\d+)\)\s*$/;

let failed = 0;

for (const file of readdirSync(COPY).filter(f => f.endsWith('.md'))) {
  console.log(`\n${file}`);
  const lines = readFileSync(join(COPY, file), 'utf8').split('\n');
  let field = null, max = 0, buf = [];

  const flush = () => {
    if (!field) return;
    // Trailing blank lines before the next heading aren't part of the field.
    const value = buf.join('\n').trim();
    const n = [...value].length;   // count graphemes-ish, not UTF-16 units
    const ok = n <= max;
    if (!ok) failed++;
    console.log(`  ${ok ? '✓' : '✗'} ${field.padEnd(18)} ${String(n).padStart(4)} / ${max}`);
    field = null; buf = [];
  };

  for (const line of lines) {
    const m = line.match(HEADING);
    if (m) { flush(); field = m[1]; max = Number(m[2]); continue; }
    if (field) buf.push(line);
  }
  flush();
}

if (failed) { console.error(`\n${failed} field(s) over limit`); process.exit(1); }
console.log('\nAll fields within limits.');
