// 本家の scratch-parser で sb3 が正しいことを確かめる。
// 実行方法: node scratch_parse.js <file.sb3>

const fs = require('fs');
const path = require('path');

let parser;
for (const spec of ['scratch-parser']) {
  try {
    parser = require(spec);
    break;
  } catch (e) {}
}
if (!parser && process.env.NODE_PATH) {
  parser = require(path.join(process.env.NODE_PATH, 'scratch-parser'));
}

const file = process.argv[2];
if (!file) {
  console.error('使い方: node scratch_parse.js <file.sb3>');
  process.exit(2);
}

parser(fs.readFileSync(file), false, (err, project) => {
  if (err) {
    console.error(`${path.basename(file)}: ${err.message || err}`);
    process.exit(1);
  }
  const root = Array.isArray(project) ? project[0] : project;
  const targets = root && root.targets ? root.targets.length : 0;
  console.log(`${path.basename(file)}: scratch-parser を通りました (${targets} targets)`);
});
