import {readFileSync} from 'node:fs';

const [baseFile, currentFile, outFile] = process.argv.slice(2);
const read = file => {
  const line = readFileSync(file, 'utf8').split('\n').find(line => line.startsWith('JSON '));
  if (!line) throw new Error(`${file} にJSON行がありません`);
  return JSON.parse(line.slice(5));
};
const base = read(baseFile);
const current = read(currentFile);
const baseRows = new Map(base.rows.map(row => [row.name, row]));
const lines = [
  '|題材|#35 interp ms|#35 wasm ms|#35 比|現在 interp ms|現在 wasm ms|現在 比|生成 ms|wasm bytes|',
  '|---|---:|---:|---:|---:|---:|---:|---:|---:|',
];
for (const row of current.rows) {
  const before = baseRows.get(row.name);
  lines.push(`|${row.name}|${before?.interpMs ?? '-'}|${before?.wasmMs ?? '-'}|${before?.ratio ?? '-'}|${row.interpMs}|${row.wasmMs}|${row.ratio}|${row.wasmGenerateMs}|${row.wasmBytes}|`);
}
const text = `${lines.join('\n')}\n`;
if (outFile) {
  const {writeFileSync} = await import('node:fs');
  writeFileSync(outFile, text);
}
process.stdout.write(text);
