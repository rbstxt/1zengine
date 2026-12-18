// TurboWarp の scratch-vm で sb3 を動かし、ペンのスタンプを比べる。
// 実行方法: node vm_compare.js <file.sb3> <expected.json>

// window を置くと Node 用の依存選択が変わるため置かない。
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

function findPenPrimitive(vm) {
  const stores = [];
  const rt = vm.runtime;
  if (rt) {
    if (typeof rt.getPrimitive === 'function') {
      try {
        const p = rt.getPrimitive('pen_stamp');
        if (p) return { get: () => p, set: (v) => { try { rt._primitives.pen_stamp = v; } catch (e) {} } };
      } catch (e) {}
    }
    stores.push(rt._primitives, rt.primitives, rt._blockPrimitives);
    for (const key of Object.keys(rt)) {
      try {
        const v = rt[key];
        if (v && typeof v === 'object' && typeof v.pen_stamp === 'function') stores.push(v);
      } catch (e) {}
    }
  }
  const em = vm.extensionManager;
  if (em) {
    for (const key of Object.keys(em)) {
      try {
        const v = em[key];
        if (v && typeof v === 'object' && typeof v.pen_stamp === 'function') stores.push(v);
      } catch (e) {}
    }
  }
  for (const store of stores) {
    if (store && typeof store.pen_stamp === 'function') {
      return { get: () => store.pen_stamp, set: (v) => { store.pen_stamp = v; } };
    }
  }
  return null;
}

function recordStamp(util, records) {
  const t = util && util.target;
  if (!t) return;
  let costume = '';
  try {
    const costumes = typeof t.getCostumes === 'function' ? t.getCostumes() : (t.sprite && t.sprite.costumes);
    const idx = t.currentCostume;
    if (costumes && costumes[idx]) costume = costumes[idx].name || '';
  } catch (e) {}
  const eff = t.effects || {};
  const rec = {
    x: t.x,
    y: t.y,
    size: t.size,
    direction: t.direction,
    costume,
    color: eff.color || 0,
    brightness: eff.brightness || 0,
    ghost: eff.ghost || 0,
    fisheye: eff.fisheye || 0,
    whirl: eff.whirl || 0,
    pixelate: eff.pixelate || 0,
    mosaic: eff.mosaic || 0,
  };
  const vars = {};
  try {
    for (const [id, v] of Object.entries(t.variables || {})) {
      vars[`${v && v.name}@${id}`] = v && v.value;
    }
  } catch (e) {}
  Object.defineProperty(rec, '_target', { value: t, enumerable: false });
  Object.defineProperty(rec, '_vars', { value: vars, enumerable: false });
  records.push(rec);
}

function close(a, b) {
  return Math.abs(a - b) <= 1e-6 + 1e-6 * Math.abs(b);
}

// 色は200で1周する。明るさは色に足されて 0〜1 に切られるので、色の値が違っても
// 同じ色になることがある。HSVA は赤い絵を使うため、赤がどう見えるかで比べる。
function tintedRed(color, brightness) {
  const turn = (((color % 200) + 200) % 200) / 200 * 6;
  return [0, 4, 2].map((shift) => {
    const distance = Math.abs(((turn + shift) % 6) - 3);
    const pure = Math.min(1, Math.max(0, distance - 1));
    return Math.min(1, Math.max(0, pure + brightness / 100));
  });
}

function sameColor(a, b) {
  const turn = Math.abs(a.color - b.color) % 200;
  if (close(Math.min(turn, 200 - turn), 0)) return true;
  if (!b.brightness) return false;
  const other = tintedRed(b.color, b.brightness);
  return tintedRed(a.color, a.brightness).every((value, i) => close(value, other[i]));
}

function debugTarget(rec) {
  if (!rec) return;
  if (rec._vars) {
    console.error('変数:', JSON.stringify(rec._vars));
    return;
  }
  const t = rec._target;
  if (!t || !t.variables) return;
  const vars = {};
  for (const [id, v] of Object.entries(t.variables)) {
    vars[`${v && v.name}@${id}`] = v && v.value;
  }
  console.error('変数:', JSON.stringify(vars));
}

async function main() {
  const sb3Path = process.argv[2];
  const expectedPath = process.argv[3];
  const expectedFile = JSON.parse(fs.readFileSync(expectedPath, 'utf8'));
  const listed = Array.isArray(expectedFile) ? expectedFile : expectedFile.stamps;
  const fps = !Array.isArray(expectedFile) && expectedFile.fps > 0 ? expectedFile.fps : 30;
  if (!Array.isArray(listed)) {
    console.error('期待するスタンプの一覧がありません');
    process.exit(2);
  }
  // 完全に透明なスタンプは、出しても出さなくても絵が同じになる。
  const visible = (stamp) => stamp.ghost < 100;
  const expected = listed.filter(visible);
  const data = fs.readFileSync(sb3Path);

  const vm = new VM();
  // コンパイル済みコードはペン拡張を直接呼ぶため、比較では通訳にする。
  try { vm.setCompilerOptions({ enabled: false }); } catch (e) {}
  try { vm.attachRenderer(universalMock()); } catch (e) {}

  let records = [];
  await vm.loadProject(data);
  // 置き換えた描画装置はフェンス計算を返せないため、比較だけで切る。
  try { vm.setRuntimeOptions({ fencing: false }); } catch (e) {}

  const found = findPenPrimitive(vm);
  if (!found) {
    console.error('ペンのスタンプの関数が見つかりません');
    const prim = vm.runtime && vm.runtime._primitives ? Object.keys(vm.runtime._primitives).filter((k) => k.includes('pen')) : [];
    console.error('pen を含む primitives:', prim.join(','));
    console.error('runtime keys:', vm.runtime ? Object.keys(vm.runtime).join(',') : 'なし');
    process.exit(2);
  }
  const original = found.get();
  found.set(function (args, util) {
    try { recordStamp(util, records); } catch (e) {}
    try { return original.call(this, args, util); } catch (e) { return 0; }
  });
  // FrameLoop を使わず、1回の _step でちょうど1フレーム進める。
  // timer と wait の元になる runtime.currentMSecs を手で進める。
  const stepMs = 1000 / fps;
  let tick = 0;
  vm.runtime.updateCurrentMSecs = function () {
    tick += 1;
    this.currentMSecs = tick * stepMs;
  };
  vm.runtime.currentStepTime = stepMs;
  vm.greenFlag();

  const maxSteps = Math.max(1000, listed.length + 100);
  let steps = 0;
  while (steps < maxSteps && vm.runtime.threads.length > 0) {
    vm.runtime._step();
    steps += 1;
  }
  if (vm.runtime.threads.length > 0) {
    console.error(`VM が終了しません: ${vm.runtime.threads.length} スレッド`);
    process.exit(1);
  }

  try { vm.stopAll(); } catch (e) {}
  try { vm.quit(); } catch (e) {}

  if (process.env.VM_COMPARE_OUT) {
    const withVars = records.map((rec) => Object.assign({}, rec, { vars: rec._vars }));
    fs.writeFileSync(process.env.VM_COMPARE_OUT, JSON.stringify(withVars));
  }
  records = records.filter(visible);
  if (records.length !== expected.length) {
    console.error(`スタンプの数が合いません: VM=${records.length} 期待=${expected.length}`);
    console.error('VM の先頭:', JSON.stringify(records.slice(0, 5)));
    console.error('期待の先頭:', JSON.stringify(expected.slice(0, 5)));
    debugTarget(records[0]);
    process.exit(1);
  }
  const fields = ['x', 'y', 'size', 'direction', 'color', 'brightness', 'ghost', 'fisheye', 'whirl', 'pixelate', 'mosaic'];
  for (let i = 0; i < expected.length; i++) {
    const a = records[i];
    const b = expected[i];
    if (a.costume !== b.costume) {
      console.error(`#${i} コスチュームが合いません: VM=${a.costume} 期待=${b.costume}`);
      console.error('VM:', JSON.stringify(a));
      console.error('期待:', JSON.stringify(b));
      debugTarget(a);
      process.exit(1);
    }
    for (const f of fields) {
      if (f === 'color' ? !sameColor(a, b) : !close(a[f], b[f])) {
        console.error(`#${i} ${f} が合いません: VM=${a[f]} 期待=${b[f]}`);
        console.error('VM:', JSON.stringify(a));
        console.error('期待:', JSON.stringify(b));
        debugTarget(a);
        process.exit(1);
      }
    }
  }
  console.log(`${path.basename(sb3Path)}: ${records.length} スタンプが一致しました`);
  // VM の内部時計が残っていても、比較が終わった時点で終わる。
  process.exit(0);
}

main().catch((e) => {
  console.error(e && e.stack ? e.stack : e);
  process.exit(1);
});
