import {readFileSync} from 'node:fs';
import {performance} from 'node:perf_hooks';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

// 使い方: node tools/bench/vm-speed.mjs [out-dir] [label] [workloads-dir]
const outDir = resolve(process.argv[2] ?? 'out');
const label = process.argv[3] ?? 'current';
const workloadsDir = process.argv[4] ?? 'workloads';
const frames = Number(process.env.VM_SPEED_FRAMES ?? 90);
const reps = Number(process.env.VM_SPEED_REPS ?? 7);
const warm = 5;
const fps = 60;

const moduleUrl = pathToFileURL(resolve(outDir, 'ez_bench.mjs')).href;
const bench = await import(moduleUrl);
await bench.default({module_or_path: readFileSync(resolve(outDir, 'ez_bench_bg.wasm'))});
const {vmBenchSetup, vmBenchRun} = bench;

const median = values => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
};
const round = value => Math.round(value * 1000) / 1000;

async function measure(bytes, generate) {
  const meta = JSON.parse(await vmBenchSetup(bytes, false, generate));
  vmBenchRun(0, fps, warm);
  const started = performance.now();
  const commands = vmBenchRun(warm / fps, fps, frames);
  const ms = (performance.now() - started) / frames;
  return {ms, commands, meta};
}

const names = ['many_small', 'full_screen_alpha', 'changing_costumes', 'image_sequence', 'shapes', 'compute'];
const rows = [];
for (const name of names) {
  const bytes = readFileSync(resolve(workloadsDir, `${name}.1z`));
  const interp = [];
  const wasm = [];
  const metas = [];
  let commands = 0;
  for (let round = 0; round < reps; round += 1) {
    const plain = await measure(bytes, false);
    interp.push(plain.ms);
    const generated = await measure(bytes, true);
    wasm.push(generated.ms);
    metas.push(generated.meta);
    commands = generated.commands;
  }
  const interpMs = median(interp);
  const wasmMs = median(wasm);
  const meta = metas.at(-1);
  const row = {
    name,
    interpMs: round(interpMs),
    wasmMs: round(wasmMs),
    ratio: round(wasmMs / interpMs),
    mode: meta.mode,
    wasmGenerateMs: round(meta.wasmMs),
    wasmBytes: meta.wasmBytes,
    commands,
  };
  rows.push(row);
  console.log([
    row.name,
    `interp=${row.interpMs}ms`,
    `wasm=${row.wasmMs}ms`,
    `ratio=${row.ratio}`,
    `mode=${row.mode}`,
    `generate=${row.wasmGenerateMs}ms`,
    `bytes=${row.wasmBytes}`,
  ].join(' '));
}
console.log(`JSON ${JSON.stringify({label, frames, reps, rows})}`);
