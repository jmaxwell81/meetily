import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import ts from 'typescript';
import { fileURLToPath } from 'node:url';

const file = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'src', 'lib', 'catch-up.ts');
const compiled = ts.transpileModule(fs.readFileSync(file, 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
}).outputText;
const module = { exports: {} };
vm.runInNewContext(compiled, { exports: module.exports, module, Number, String, Math });
const c = module.exports;

assert.equal(c.CATCH_UP_PRESETS.map(p => p.seconds).join(), "30,60,120,300,600");

assert.equal(c.clampWindowSeconds('90'), 90);
assert.equal(c.clampWindowSeconds(' 5 '), 5);
assert.equal(c.clampWindowSeconds(3600), 3600);
for (const bad of ['4', '3601', '', 'abc', null, undefined, NaN]) assert.equal(c.clampWindowSeconds(bad), null, String(bad));

assert.equal(c.parseTimeInput('90'), 90);
assert.equal(c.parseTimeInput('1:30'), 90);
assert.equal(c.parseTimeInput('1:02:03'), 3723);
for (const bad of ['', 'a', '1:2:3:4', '-5', '1:xx']) assert.equal(c.parseTimeInput(bad), null, bad);

assert.equal(c.formatClock(65.9), '01:05');
assert.equal(c.formatClock(3725), '1:02:05');
assert.equal(c.describeWindow(30), '30 seconds');
assert.equal(c.describeWindow(120), '2 min');
assert.equal(c.describeWindow(90), '01:30');

const segs = c.toCatchUpSegments([
  { text: 'a', audio_start_time: 1, audio_end_time: 3 },
  { text: '  ', audio_start_time: 4, audio_end_time: 5 },
  { text: 'no time' },
  { text: 'open end', audio_start_time: 6 },
]);
assert.deepEqual(JSON.parse(JSON.stringify(segs)), [
  { start: 1, end: 3, text: 'a' },
  { start: 6, end: 6, text: 'open end' },
]);

assert.equal(c.toCatchUpSegments([{ text: 'hi', audio_start_time: 2, speaker: 'Others' }])[0].speaker, 'Others');

const store = new Map();
const fake = { getItem: k => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) };
assert.equal(c.readSavedWindow(fake), null);
c.saveWindow(fake, 75);
assert.equal(c.readSavedWindow(fake), 75);
store.set(c.CATCH_UP_STORAGE_KEY, '99999');
assert.equal(c.readSavedWindow(fake), null);
const throwing = { getItem() { throw new Error('blocked'); }, setItem() { throw new Error('blocked'); } };
assert.equal(c.readSavedWindow(throwing), null);
c.saveWindow(throwing, 60);
assert.equal(c.readSavedWindow(undefined), null);
console.log('catch-up tests passed');
