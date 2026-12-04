import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import ts from 'typescript';
import { fileURLToPath } from 'node:url';

const file = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'src', 'lib', 'speaker.ts');
const compiled = ts.transpileModule(fs.readFileSync(file, 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
}).outputText;
const module = { exports: {} };
vm.runInNewContext(compiled, { exports: module.exports, module, Math, String });
const s = module.exports;

assert.equal(s.toSpeaker('Me'), 'Me');
assert.equal(s.toSpeaker('Others'), 'Others');
assert.equal(s.toSpeaker('Audio'), undefined);
assert.equal(s.toSpeaker(''), undefined);
assert.equal(s.toSpeaker(undefined), undefined);

const segs = [{ speaker: 'Me' }, { speaker: 'Me' }, { speaker: 'Others' }, { speaker: 'Others' }, {}, { speaker: 'Me' }];
assert.deepEqual(segs.map((_, i) => s.startsSpeakerRun(segs, i)), [true, false, true, false, false, true]);

assert.equal(s.formatClock(65.9, '?'), '[01:05]');
assert.equal(s.formatClock(undefined, '14:30:05'), '14:30:05');
assert.equal(s.formatTranscriptLine('[01:05]', 'Me', 'hello'), '[01:05] Me: hello');
assert.equal(s.formatTranscriptLine('[01:05]', 'Others', 'hi'), '[01:05] Others: hi');
assert.equal(s.formatTranscriptLine('[01:05]', '', 'old'), '[01:05] old');
assert.equal(s.formatTranscriptLine('[01:05]', undefined, 'old'), '[01:05] old');
console.log('speaker ok');
