import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import ts from 'typescript';
import { fileURLToPath } from 'node:url';

const file = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'src', 'lib', 'strata-provider.ts');
const compiled = ts.transpileModule(fs.readFileSync(file, 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
}).outputText;
const module = { exports: {} };
vm.runInNewContext(compiled, { exports: module.exports, module });
const { isStrataEndpoint, providerSelectValue, STRATA_DEFAULT_ENDPOINT } = module.exports;

assert.equal(isStrataEndpoint(STRATA_DEFAULT_ENDPOINT), true);
assert.equal(isStrataEndpoint(' http://localhost:8082/v1/ '), true);
assert.equal(isStrataEndpoint('http://127.0.0.1:8000/v1'), false);
assert.equal(isStrataEndpoint(null), false);
assert.equal(providerSelectValue('custom-openai', STRATA_DEFAULT_ENDPOINT), 'strata');
assert.equal(providerSelectValue('custom-openai', 'http://x/v1'), 'custom-openai');
assert.equal(providerSelectValue('ollama', STRATA_DEFAULT_ENDPOINT), 'ollama');
console.log('strata-provider tests passed');
