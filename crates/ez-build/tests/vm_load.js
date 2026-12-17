// TurboWarp の scratch-vm で sb3 を読み込めることを確かめる。
// 実行方法: node vm_load.js <file.sb3>

if (!global.navigator) global.navigator = { userAgent: 'Node.js' };
if (!global.document) global.document = { hidden: false };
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

async function main() {
  const sb3Path = process.argv[2];
  if (!sb3Path) {
    console.error('使い方: node vm_load.js <file.sb3>');
    process.exit(2);
  }
  const vm = new VM();
  try { vm.setCompilerOptions({ enabled: false }); } catch (e) {}
  try { vm.attachRenderer(universalMock()); } catch (e) {}
  await vm.loadProject(fs.readFileSync(sb3Path));
  const count = vm.runtime.targets.length;
  if (count < 2) throw new Error(`target が足りません: ${count}`);
  console.log(`${path.basename(sb3Path)}: 読み込めました`);
  try { vm.quit(); } catch (e) {}
  process.exit(0);
}

main().catch((e) => {
  console.error(e && e.stack ? e.stack : e);
  process.exit(1);
});
