// TurboWarp の scratch-vm で sb3 の 1 フレームの時間と実行ブロック数を測る。
// 実行方法: node vm_perf.js <前のsb3> <後のsb3>

if (!global.navigator) global.navigator = { userAgent: 'Node.js' };
if (!global.document) global.document = { hidden: false };
if (!global.window) global.window = { performance: global.performance };
if (!global.AudioContext) {
  global.AudioContext = class {
    constructor() { this.currentTime = 0; this.destination = {}; this.state = 'running'; }
    createGain() { return { gain: {}, connect() {} }; }
    createBufferSource() { return { buffer: null, connect() {}, start() {}, stop() {} }; }
    createBuffer() { return { duration: 0, getChannelData: () => new Float32Array(0) }; }
    decodeAudioData(data, ok) { if (ok) ok(this.createBuffer()); return Promise.resolve(this.createBuffer()); }
    resume() { return Promise.resolve(); }
    close() { return Promise.resolve(); }
  };
}

const fs = require('fs');
const path = require('path');

let VM;
for (const spec of ['@turbowarp/scratch-vm', 'scratch-vm']) {
  try {
    const m = require(spec);
    VM = m.default || m;
    break;
  } catch (e) {}
}
if (!VM && process.env.NODE_PATH) {
  for (const rel of ['@turbowarp/scratch-vm', 'scratch-vm']) {
    try {
      const m = require(path.join(process.env.NODE_PATH, rel));
      VM = m.default || m;
      break;
    } catch (e) {}
  }
}
if (typeof VM !== 'function' && VM && typeof VM.VirtualMachine === 'function') VM = VM.VirtualMachine;

function universalMock() {
  const fn = function () {};
  const proxy = new Proxy(fn, {
    get(t, prop) {
      if (prop === Symbol.toPrimitive) return () => 0;
      if (prop === 'then') return undefined;
      return proxy;
    },
    apply() { return proxy; },
  });
  return proxy;
}

async function startVm(file, compilerEnabled, profiling) {
  const vm = new VM();
  try { vm.setCompilerOptions({ enabled: compilerEnabled }); } catch (e) {}
  try { vm.attachRenderer(universalMock()); } catch (e) {}
  try { vm.setRuntimeOptions({ fencing: false }); } catch (e) {}
  await vm.loadProject(fs.readFileSync(file));
  if (profiling) {
    vm.runtime.enableProfiling(() => {});
  }
  const stepMs = 1000 / 60;
  let tick = 0;
  vm.runtime.updateCurrentMSecs = function () {
    tick += 1;
    this.currentMSecs = tick * stepMs;
  };
  vm.runtime.currentStepTime = stepMs;
  vm.greenFlag();
  return vm;
}

function median(values) {
  const sorted = values.slice().sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)] || 0;
}

async function measureTime(file) {
  const samples = [];
  for (let round = 0; round < 3; round++) {
    const vm = await startVm(file, true, false);
    for (let i = 0; i < 2; i++) vm.runtime._step();
    for (let i = 0; i < 8 && vm.runtime.threads.length > 0; i++) {
      const start = performance.now();
      vm.runtime._step();
      samples.push(performance.now() - start);
    }
    try { vm.stopAll(); } catch (e) {}
    try { vm.quit(); } catch (e) {}
  }
  return {
    median: median(samples),
    min: samples.reduce((a, b) => Math.min(a, b), Infinity),
    mean: samples.reduce((a, b) => a + b, 0) / Math.max(1, samples.length),
    samples: samples.length,
  };
}

async function measureBlocks(file) {
  const vm = new VM();
  try { vm.setCompilerOptions({ enabled: false }); } catch (e) {}
  try { vm.attachRenderer(universalMock()); } catch (e) {}
  try { vm.setRuntimeOptions({ fencing: false }); } catch (e) {}
  await vm.loadProject(fs.readFileSync(file));
  let counted = 0;
  vm.runtime.enableProfiling((frame) => {
    if (typeof frame.arg === 'string') counted += frame.count;
  });
  const stepMs = 1000 / 60;
  let tick = 0;
  vm.runtime.updateCurrentMSecs = function () {
    tick += 1;
    this.currentMSecs = tick * stepMs;
  };
  vm.runtime.currentStepTime = stepMs;
  vm.greenFlag();
  for (let i = 0; i < 2; i++) vm.runtime._step();
  counted = 0;
  vm.runtime._step();
  try { vm.stopAll(); } catch (e) {}
  try { vm.quit(); } catch (e) {}
  return counted;
}

async function measure(file) {
  const time = await measureTime(file);
  const blocks = await measureBlocks(file);
  return { ms: time.min, medianMs: time.median, meanMs: time.mean, samples: time.samples, blocks };
}

async function main() {
  const beforeFile = process.argv[2];
  const afterFile = process.argv[3];
  if (!beforeFile || !afterFile) {
    console.error('前と後の sb3 を指定してください');
    process.exit(2);
  }
  const before = await measure(beforeFile);
  const after = await measure(afterFile);
  console.log(JSON.stringify({
    name: path.basename(afterFile),
    before,
    after,
    msRatio: before.ms > 0 ? after.ms / before.ms : 1,
    blockRatio: before.blocks > 0 ? after.blocks / before.blocks : 1,
  }));
  // VM の内部時計が残っていても、計測が終わった時点で終わる。
  process.exit(0);
}

main().catch((e) => {
  console.error(e && e.stack ? e.stack : e);
  process.exit(1);
});
