#!/usr/bin/env node
/**
 * Emits each store text field as its own plain .txt file, so nothing gets
 * copy-pasted into a console with a stray markdown heading attached.
 *
 *   node deploy/store/print-copy.mjs                 # write build/fields/*.txt
 *   node deploy/store/print-copy.mjs play title  # print one field to stdout
 */

import { readFileSync, readdirSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join, basename } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = dirname(fileURLToPath(import.meta.url));
const COPY = join(ROOT, 'copy');
const OUT = join(ROOT, 'build', 'fields');
const HEADING = /^##\s+(\w+)\s+\(max\s+(\d+)\)\s*$/;

/** Parses one copy/*.md into { field: {value, max} }. */
function parse(file) {
  const fields = {};
  let field = null, max = 0, buf = [];
  const flush = () => {
    if (field) fields[field] = { value: buf.join('\n').trim(), max };
    field = null; buf = [];
  };
  for (const line of readFileSync(file, 'utf8').split('\n')) {
    const m = line.match(HEADING);
    if (m) { flush(); field = m[1]; max = Number(m[2]); continue; }
    if (field) buf.push(line);
  }
  flush();
  return fields;
}

const [wantDoc, wantField] = process.argv.slice(2);

if (wantDoc && wantField) {
  const fields = parse(join(COPY, `${wantDoc}.md`));
  const f = fields[wantField];
  if (!f) {
    console.error(`no field "${wantField}" in ${wantDoc}.md — have: ${Object.keys(fields).join(', ')}`);
    process.exit(1);
  }
  process.stdout.write(f.value + '\n');
  process.exit(0);
}

rmSync(OUT, { recursive: true, force: true });
mkdirSync(OUT, { recursive: true });
for (const md of readdirSync(COPY).filter(f => f.endsWith('.md'))) {
  const doc = basename(md, '.md');
  const fields = parse(join(COPY, md));
  for (const [name, { value, max }] of Object.entries(fields)) {
    writeFileSync(join(OUT, `${doc}.${name}.txt`), value);
    console.log(`  ${doc}.${name}.txt  ${[...value].length}/${max}`);
  }
}
console.log(`\nWritten to ${OUT}`);
