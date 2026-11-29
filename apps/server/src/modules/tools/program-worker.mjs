import { parentPort, workerData } from 'node:worker_threads';
import variant from '@jitl/quickjs-wasmfile-release-asyncify';
import { newQuickJSAsyncWASMModuleFromVariant } from 'quickjs-emscripten-core';

function call(name, args) {
  return new Promise((resolve, reject) => {
    parentPort.once('message', reply => reply.error ? reject(new Error(reply.error)) : resolve(reply.json));
    parentPort.postMessage({ type: 'call', name, args });
  });
}

async function evaluate(code) {
  const module = await newQuickJSAsyncWASMModuleFromVariant(variant);
  const vm = module.newContext();
  const catalog = workerData.catalog;
  let calls = 0;
  let refused;
  let cpuUntil = performance.now() + (catalog ? 1000 : 250);
  const deadline = performance.now() + 30_000;
  const stopped = () => performance.now() >= deadline || performance.now() >= cpuUntil;
  try {
    vm.runtime.setMemoryLimit(8 * 1024 * 1024);
    vm.runtime.setMaxStackSize(128 * 1024);
    vm.runtime.setInterruptHandler(stopped);
    const invoke = vm.newAsyncifiedFunction('invoke', async (operation, input) => {
      if (stopped() || ++calls > 16) throw new Error('Tool program limit reached.');
      if (vm.typeof(operation) !== 'string' || vm.typeof(input) !== 'string') throw new Error('Expected a tool name and JSON arguments.');
      const name = vm.getString(operation), raw = vm.getString(input);
      if (name.length > 100 || raw.length > 32_768) throw new Error('Tool input is too large.');
      const args = JSON.parse(raw);
      if (!args || typeof args !== 'object' || Array.isArray(args)) throw new Error('Tool arguments must be an object.');
      const before = performance.now();
      if (refused) throw refused;
      let result;
      try { result = await call(name, args); }
      catch {
        refused = new Error('An operation was unavailable or refused. Check its schema and program mode with search.');
        throw refused;
      }
      cpuUntil += performance.now() - before;
      if (stopped() || result.length > 524_288) throw new Error('Tool response exceeds the program limit.');
      return vm.newString(result);
    });
    let source;
    if (catalog) {
      invoke.dispose();
      const describe = vm.newFunction('describe', index => {
        const i = vm.getNumber(index);
        if (!Number.isSafeInteger(i) || i < 0 || i >= catalog.length) throw new Error('Unknown catalog entry.');
        return vm.newString(JSON.stringify(catalog[i]));
      });
      describe.consume(fn => vm.setProp(vm.global, 'describe', fn));
      source = `const catalog = new Array(${catalog.length});
        for (let i=0; i<catalog.length; i++) Object.defineProperty(catalog, i, {enumerable:true,get:()=>JSON.parse(describe(i))});
        JSON.stringify((function(){ "use strict";\n${code}\n})())`;
    } else {
      invoke.consume(fn => vm.setProp(vm.global, 'invoke', fn));
      source = 'JSON.stringify((function(call) { "use strict";\n' + code + '\n})(function(name, args = {}) { return JSON.parse(invoke(name, JSON.stringify(args))); }))';
    }
    const result = await vm.evalCodeAsync(source, 'tool-program.js', { type: 'global' });
    if (result.error) {
      result.error.dispose();
      throw refused ?? new Error('Tool program failed or reached its limit. Check the code and return a JSON value.');
    }
    return result.value.consume(value => {
      if (refused) throw refused;
      if (vm.typeof(value) !== 'string') throw new Error('Return a JSON value from the program.');
      const json = vm.getString(value);
      if (json.length > 65_536) throw new Error('Return a smaller result from the program.');
      JSON.parse(json);
      return json;
    });
  } finally { vm.dispose(); }
}

try {
  parentPort.postMessage({ type: 'result', json: await evaluate(workerData.code) });
} catch (error) {
  parentPort.postMessage({ type: 'error', error: error.message });
}
