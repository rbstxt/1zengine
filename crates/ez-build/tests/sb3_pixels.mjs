// 書き出した .sb3 を TurboWarp のレンダラーで描き、ez-render の絵と画素で比べる。
//
// node sb3_pixels.mjs --sb3 <file> --ez <dir> --out <dir> --times 1.02,2.52 \
//   --limits on|off [--max-ratio 0.01] [--threshold 48]
//
// 必要なもの（NODE_PATH で探す）: playwright, pngjs, @turbowarp/packager
// ez 側の絵は `cargo run -p ez-render --example render_1z` が書く `t<秒>.png`。
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';

const require = createRequire(path.join(process.env.NODE_PATH?.split(path.delimiter)[0] ?? process.cwd(), 'x.js'));
const {chromium} = require('playwright');
const {PNG} = require('pngjs');
const scaffolding = require.resolve('@turbowarp/packager/dist/scaffolding/scaffolding-full.js');

const args = Object.fromEntries(process.argv.slice(2).reduce((pairs, v, i, all) => (
  v.startsWith('--') ? [...pairs, [v.slice(2), all[i + 1]]] : pairs), []));
for (const key of ['sb3', 'ez', 'out', 'times', 'limits']) {
  if (!args[key]) { console.error(`--${key} が必要です`); process.exit(2); }
}
const labels = args.times.split(',');
const limits = args.limits === 'on';
// 色の差がこれを超えた画素を「違う画素」と数える。
const threshold = Number(args.threshold ?? 48);
// 違う画素の割合がこれを超えた時刻を失敗にする。
const maxRatio = Number(args['max-ratio'] ?? 0.01);
fs.mkdirSync(args.out, {recursive: true});

const browser = await chromium.launch({args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist']});
const page = await browser.newPage({viewport: {width: 480, height: 360}, deviceScaleFactor: 1});
page.on('console', msg => { if (msg.type() === 'error') console.error('[page]', msg.text()); });
await page.setContent('<!doctype html><meta charset="utf-8"><div id="stage" style="width:480px;height:360px"></div>');
await page.addScriptTag({path: scaffolding});

const frames = await page.evaluate(async ({sb3, labels, limits}) => {
  const s = new Scaffolding.Scaffolding();
  s.width = 480; s.height = 360; s.resizeMode = 'preserve-ratio';
  s.setup(); s.appendTo(document.getElementById('stage'));
  const vm = s.vm, rt = vm.runtime, renderer = vm.renderer;
  vm.setCompilerOptions({enabled: true, warpTimer: false});
  // fencing と miscLimits は Scratch の既定では有効。
  vm.setRuntimeOptions({fencing: limits, miscLimits: limits});
  const bytes = Uint8Array.from(atob(sb3), c => c.charCodeAt(0));
  await s.loadProject(bytes.buffer);
  vm.stop?.();
  clearInterval(rt._steppingInterval); rt.frameLoop?.stop?.();
  renderer.resize(480, 360);
  rt.audioEngine?.audioContext?.suspend?.();
  // SVG の絵は画像の読み込みを待ってから描けるようになる。待たずにスタンプすると何も描かれない。
  await new Promise(r => setTimeout(r, 500));
  for (let i = 0; i < 200; i++) {
    if (renderer._allSkins.every(skin => !skin || skin._svgImageLoaded !== false)) break;
    await new Promise(r => setTimeout(r, 50));
  }

  // 時計を手で進める。timer の元は runtime.currentMSecs。
  const stepMs = 1000 / 60;
  let nextMs = 0;
  rt.updateCurrentMSecs = function () { this.currentMSecs = nextMs; };
  rt.currentStepTime = stepMs;
  const clock = rt.ioDevices.clock;
  const step = ms => { nextMs = ms; rt._step(); };

  // 緑の旗もタイマーをリセットするので、作品自身のリセットを待つのは旗のあとから。
  vm.greenFlag();
  let resetAt = null;
  const reset = clock.resetProjectTimer.bind(clock);
  clock.resetProjectTimer = () => { reset(); resetAt = rt.currentMSecs; };
  for (let i = 0; resetAt === null; i++) {
    if (i > 3000) throw new Error('タイマーのリセットに届きません');
    step(nextMs + stepMs);
  }
  const gl = renderer.gl;
  const out = [];
  for (const label of labels) {
    const target = resetAt + Number(label) * 1000;
    while (nextMs + stepMs < target) step(nextMs + stepMs);
    // ちょうどその時刻で timer を読ませる。
    step(target);
    // 待つと描画バッファが消えるので、描いた直後に同じ処理の中で読む。
    renderer.draw();
    const w = gl.drawingBufferWidth, h = gl.drawingBufferHeight;
    const px = new Uint8Array(w * h * 4);
    gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, px);
    let bin = '';
    for (let i = 0; i < px.length; i += 0x8000) bin += String.fromCharCode(...px.subarray(i, i + 0x8000));
    out.push({label, w, h, data: btoa(bin), timer: clock.projectTimer()});
  }
  return out;
}, {sb3: fs.readFileSync(args.sb3).toString('base64'), labels, limits});
await browser.close();

const rows = [];
let failed = false;
for (const frame of frames) {
  const {w, h} = frame;
  const gl = Buffer.from(frame.data, 'base64');
  const tw = new PNG({width: w, height: h});
  // WebGL は下の行から返す。
  for (let y = 0; y < h; y++) gl.copy(tw.data, y * w * 4, (h - 1 - y) * w * 4, (h - y) * w * 4);
  for (let i = 3; i < tw.data.length; i += 4) tw.data[i] = 255;
  const ez = PNG.sync.read(fs.readFileSync(path.join(args.ez, `t${frame.label}.png`)));
  if (ez.width !== w || ez.height !== h) {
    console.error(`t=${frame.label}: 大きさが違います ez=${ez.width}x${ez.height} TurboWarp=${w}x${h}`);
    process.exit(1);
  }
  const diff = new PNG({width: w, height: h});
  const chan = (a, i, b, j) => Math.max(
    Math.abs(a[i] - b[j]), Math.abs(a[i + 1] - b[j + 1]), Math.abs(a[i + 2] - b[j + 2]));
  // ふちの滑らかさ（アンチエイリアス）は2つのレンダラーで1画素ほどずれる。
  // 相手の絵の周り1画素に近い色があれば、その画素は違うと数えない。
  const near = (a, b, x, y) => {
    const i = (y * w + x) * 4;
    for (let dy = -1; dy <= 1; dy++) {
      for (let dx = -1; dx <= 1; dx++) {
        const nx = x + dx, ny = y + dy;
        if (nx < 0 || ny < 0 || nx >= w || ny >= h) continue;
        if (chan(a, i, b, (ny * w + nx) * 4) <= threshold) return true;
      }
    }
    return false;
  };
  let raw = 0, over = 0, sum = 0, max = 0;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4;
      const d = chan(tw.data, i, ez.data, i);
      sum += d; max = Math.max(max, d);
      const gray = Math.round((tw.data[i] + tw.data[i + 1] + tw.data[i + 2]) / 3 * 0.3 + 178);
      if (d <= threshold) {
        diff.data.set([gray, gray, gray, 255], i);
      } else if (near(tw.data, ez.data, x, y) && near(ez.data, tw.data, x, y)) {
        // ふちのずれだけの画素は黄色。
        raw++;
        diff.data.set([255, 200, 0, 255], i);
      } else {
        raw++; over++;
        diff.data.set([255, 0, 0, 255], i);
      }
    }
  }
  const ratio = over / (w * h);
  const ok = ratio <= maxRatio;
  failed ||= !ok;
  const name = `t${frame.label}`;
  fs.writeFileSync(path.join(args.out, `${name}.turbowarp.png`), PNG.sync.write(tw));
  fs.copyFileSync(path.join(args.ez, `${name}.png`), path.join(args.out, `${name}.ez.png`));
  fs.writeFileSync(path.join(args.out, `${name}.diff.png`), PNG.sync.write(diff));
  rows.push({label: frame.label, timer: frame.timer, raw: raw / (w * h), ratio, mean: sum / (w * h), max, ok});
}

const mode = limits ? '制限あり（既定）' : '制限なし';
const lines = [
  `### ${mode}`,
  '',
  `色の差が ${threshold} を超え、周り1画素にも近い色がない画素（diff の赤）が ${(maxRatio * 100).toFixed(2)}% を超えたら失敗。ふちのずれだけの画素は黄色で、数えない。`,
  '',
  '| 秒 | timer | 違う画素 | うち ふち以外 | 平均の差 | 最大の差 | 結果 |',
  '| ---: | ---: | ---: | ---: | ---: | ---: | --- |',
  ...rows.map(r => `| ${r.label} | ${r.timer.toFixed(3)} | ${(r.raw * 100).toFixed(3)}% | ${(r.ratio * 100).toFixed(3)}% | ${r.mean.toFixed(2)} | ${r.max} | ${r.ok ? '一致' : '不一致'} |`),
  '',
];
fs.writeFileSync(path.join(args.out, 'summary.md'), lines.join('\n'));
console.log(lines.join('\n'));
process.exit(failed ? 1 : 0);
