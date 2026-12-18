// ブロック欄の配置を、本物の Scratch Blocks が組んだ同じブロックと比べる。
//
// node compare.mjs --report <layout_report の JSON> --blocks <fetch.sh の出力先> --out <dir>
//
// 必要なもの（NODE_PATH で探す）: playwright
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';

const require = createRequire(path.join(process.env.NODE_PATH?.split(path.delimiter)[0] ?? process.cwd(), 'x.js'));
const {chromium} = require('playwright');

const args = Object.fromEntries(process.argv.slice(2).reduce((pairs, v, i, all) => (
  v.startsWith('--') ? [...pairs, [v.slice(2), all[i + 1]]] : pairs), []));
for (const key of ['report', 'blocks', 'out']) {
  if (!args[key]) { console.error(`--${key} が必要です`); process.exit(2); }
}
fs.mkdirSync(args.out, {recursive: true});
const cases = JSON.parse(fs.readFileSync(args.report, 'utf8'));
// f32 の丸めだけを許す。1 画素の何分の一でも、意図しないずれなら落とす。
const TOLERANCE = 0.02;

const browser = await chromium.launch();
const page = await browser.newPage({viewport: {width: 1600, height: 1000}});
page.on('pageerror', error => console.error('[page]', error.message));
await page.setContent('<!doctype html><meta charset="utf-8"><div id="w" style="width:1600px;height:1000px"></div>');
for (const file of ['blockly_compressed_vertical.js', 'msg/messages.js', 'blocks_compressed.js', 'blocks_compressed_vertical.js', 'msg/scratch_msgs.js']) {
  await page.addScriptTag({path: path.join(args.blocks, file)});
}

const measure = async report => page.evaluate(report => {
  const NS = 'http://www.w3.org/1999/xhtml';
  const plain = text => text.replace(/\s/g, ' ');
  const palette = report.palette;
  for (const key of Object.keys(palette)) {
    if (palette[key] && typeof palette[key] === 'object' && Blockly.Colours[key]) {
      Object.assign(Blockly.Colours[key], palette[key]);
    } else {
      Blockly.Colours[key] = palette[key];
    }
  }
  document.getElementById('w').textContent = '';
  // 既定のツールボックスは比べるブロックではない。欄の幅を unknown に混ぜないよう外す。
  Blockly.Blocks.defaultToolbox = null;
  const workspace = Blockly.inject('w', {
    media: 'media/', scrollbars: true, sounds: false, comments: false, readOnly: false,
    zoom: {controls: false, wheel: false, startScale: 1},
  });
  // 書体の違いを寸法の差に混ぜない。文字の幅は 1zengine の測った値を両方で使う。
  const widths = new Map(Object.entries(report.widths).map(([text, width]) => [plain(text), width]));
  const unknown = new Set();
  Blockly.Field.getCachedWidth = element => {
    const text = plain(element.textContent);
    // 色の欄は空の代わりに NBSP を測るが、1zengine 側は空文字で持つ。幅はブロックの最小幅に収まる。
    if (!widths.has(text) && text.trim() !== '') unknown.add(text);
    return widths.get(text) ?? text.length * 8;
  };

  const byId = new Map(report.blocks.map(block => [block.id, block]));
  const real = new Set(['math_number', 'text', 'argument_reporter_string_number', 'argument_reporter_boolean',
    'data_variable', 'data_listcontents', 'procedures_definition', 'procedures_prototype', 'colour_picker']);
  const types = new Map();
  const define = block => {
    const json = {extensions: []};
    if (block.shape === 'round' || block.shape === 'boolean') {
      json.output = block.shape === 'boolean' ? 'Boolean' : null;
      json.outputShape = block.shape === 'boolean' ? Blockly.OUTPUT_SHAPE_HEXAGONAL : Blockly.OUTPUT_SHAPE_ROUND;
    } else {
      if (block.shape !== 'hat') json.previousStatement = null;
      if (block.shape !== 'cap') json.nextStatement = null;
    }
    let row = 0;
    const push = (message, args) => {
      json[`message${row}`] = message;
      json[`args${row}`] = args;
      row += 1;
    };
    for (const item of block.rows) {
      if (item.statement) {
        push('%1', [{type: 'input_statement', name: item.statement}]);
        continue;
      }
      const args = item.inline.map((token, index) => {
        const name = token.name ?? `_${row}_${index}`;
        switch (token.kind) {
          case 'label': return {type: 'field_label', text: token.text};
          case 'input':
            // チェックボックスは本家のブロックにない。同じ幅の絵を置き、ほかの部品のずれだけを見る。
            if (token.checkbox) return {type: 'field_image', src: '', width: 14, height: 12, alt: ''};
            return {type: 'input_value', name, ...(token.boolean ? {check: 'Boolean'} : {})};
          case 'field_colour_slider': return {type: 'input_value', name};
          case 'field_input': return {type: 'field_input', name, text: token.text};
          case 'field_number': return {type: 'field_number', name, value: token.text};
          case 'field_numberdropdown':
            return {type: 'field_numberdropdown', name, value: token.text, options: [[token.text, token.text]]};
          case 'field_label_serializable':
          case 'field_variable_getter': return {type: 'field_label_serializable', name, text: token.text};
          case 'field_dropdown':
          case 'field_dropdown_search':
          case 'field_variable': return {type: 'field_dropdown', name, options: [[token.text, token.text]]};
          default: throw new Error(`知らない欄です: ${token.kind}`);
        }
      });
      push(args.map((_, index) => `%${index + 1}`).join(' '), args);
    }
    const key = JSON.stringify([json, block.category]);
    let type = types.get(key);
    if (!type) {
      type = `ref_${types.size}`;
      types.set(key, type);
      const colours = palette[block.category];
      Blockly.Blocks[type] = {init() {
        this.jsonInit(json);
        this.setColourFromRawValues_(colours.primary, colours.secondary, colours.tertiary, colours.quaternary);
      }};
    }
    return type;
  };
  const el = (tag, attrs = {}) => {
    const node = document.createElementNS(NS, tag);
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
    return node;
  };
  const build = id => {
    const block = byId.get(id);
    const isReal = real.has(block.opcode);
    const node = el(block.shadow ? 'shadow' : 'block', {id, type: isReal ? block.opcode : define(block)});
    if (block.mutation) node.append(el('mutation', block.mutation));
    if (isReal) {
      for (const [name, text] of Object.entries(block.fields)) {
        const field = el('field', {name});
        field.textContent = text;
        node.append(field);
      }
    } else {
      for (const token of block.rows.flatMap(row => row.inline ?? [])) {
        if (token.kind !== 'field_colour_slider') continue;
        const value = el('value', {name: token.name});
        const shadow = el('shadow', {type: 'colour_picker', id: `${id}/${token.name}`});
        const field = el('field', {name: 'COLOUR'});
        field.textContent = token.text;
        shadow.append(field);
        value.append(shadow);
        node.append(value);
      }
    }
    const statements = new Set(block.rows.map(row => row.statement).filter(Boolean));
    const checkboxes = new Set(block.rows.flatMap(row => row.inline ?? [])
      .filter(token => token.checkbox).map(token => token.name));
    for (const [name, child] of Object.entries(block.inputs)) {
      if (checkboxes.has(name) || !byId.has(child)) continue;
      const input = el(statements.has(name) ? 'statement' : 'value', {name});
      input.append(build(child));
      node.append(input);
    }
    if (block.next && byId.has(block.next)) {
      const next = el('next');
      next.append(build(block.next));
      node.append(next);
    }
    return node;
  };

  const hex = value => {
    if (!value || value === 'none') return null;
    const context = hex.context ??= document.createElement('canvas').getContext('2d');
    context.fillStyle = value;
    const style = context.fillStyle.toLowerCase();
    const rgba = style.match(/^rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\)$/);
    if (!rgba) return style;
    const part = value => Number(value).toString(16).padStart(2, '0');
    const alpha = rgba[4] === undefined ? 1 : Number(rgba[4]);
    const a = Math.round(alpha * 255);
    return `#${part(rgba[1])}${part(rgba[2])}${part(rgba[3])}${a === 255 ? '' : part(a)}`;
  };
  const translate = node => {
    const matrix = node.transform.baseVal.consolidate()?.matrix;
    return matrix ? [matrix.e, matrix.f] : [0, 0];
  };
  const result = {blocks: {}, errors: []};
  const roots = report.roots.filter(id => byId.has(id));
  for (const root of roots) {
    let top;
    try {
      top = Blockly.Xml.domToBlock(build(root), workspace);
    } catch (error) {
      result.errors.push(`${byId.get(root).opcode}: ${error.message}`);
      continue;
    }
    const origin = byId.get(root).at;
    top.moveBy(origin[0], origin[1]);
    for (const svg of top.getDescendants(false)) {
      const at = svg.getRelativeToSurfaceXY();
      const entry = {
        at: [at.x, at.y],
        size: [svg.svgPath_.getBBox().width, svg.height],
        fill: hex(svg.svgPath_.getAttribute('fill')),
        stroke: hex(svg.svgPath_.getAttribute('stroke')),
        texts: [], boxes: [], empty: [], editors: [],
      };
      for (const input of svg.inputList) {
        for (const field of input.fieldRow) {
          const group = field.getSvgRoot();
          if (!group || field instanceof Blockly.FieldImage) continue;
          const [x, y] = translate(group);
          if (field.textElement_ && !(field instanceof Blockly.FieldColourSlider)) {
            entry.texts.push({
              text: plain(field.textElement_.textContent),
              center: field instanceof Blockly.FieldLabel
                ? [x + field.getSize().width / 2, null]
                : [x + Number(field.textElement_.getAttribute('x')), null],
              color: hex(getComputedStyle(field.textElement_).fill),
              fontSize: parseFloat(getComputedStyle(field.textElement_).fontSize),
            });
          }
          if (field.box_) {
            const get = name => Number(field.box_.getAttribute(name));
            entry.boxes.push({
              rect: [x + get('x'), y + get('y'), get('width'), get('height')],
              fill: hex(field.box_.getAttribute('fill')),
              stroke: hex(field.box_.getAttribute('stroke')),
            });
          }
          if (field.name && field instanceof Blockly.FieldTextInput) {
            try {
              field.showEditor_();
              const div = Blockly.WidgetDiv.DIV;
              const rect = div.getBoundingClientRect();
              const matrix = svg.getSvgRoot().getScreenCTM();
              const scale = matrix?.a || 1;
              if (matrix) {
                // WidgetDiv は枠線 1px を足した外寸なので、ブロックの寸法に対応する内寸へ戻す。
                entry.editors.push({
                  name: field.name,
                  rect: [
                    (rect.left + 0.5 * scale - matrix.e) / scale,
                    (rect.top + 0.5 * scale - matrix.f) / scale,
                    (rect.width - scale) / scale,
                    (rect.height - scale) / scale,
                  ],
                });
              }
              Blockly.WidgetDiv.hide(true);
            } catch (error) {
              result.errors.push(`${svg.type}/${field.name}: ${error.message}`);
              Blockly.WidgetDiv.hide(true);
            }
          }
        }
        if (input.outlinePath && input.outlinePath.style.visibility === 'visible') {
          const [x, y] = translate(input.outlinePath);
          const box = input.outlinePath.getBBox();
          entry.empty.push({rect: [x + box.x, y + box.y, box.width, box.height], fill: hex(input.outlinePath.getAttribute('fill'))});
        }
      }
      result.blocks[svg.id] = entry;
    }
    top.dispose(false);
  }
  result.unknown = [...unknown];
  return result;
}, report);

const differences = [];
let compared = 0;
const near = (a, b) => Math.abs(a - b) <= TOLERANCE;
for (const {name, report} of cases) {
  const reference = await measure(report);
  for (const error of reference.errors) differences.push({case: name, opcode: '', what: 'エラー', ours: '', theirs: error});
  for (const text of reference.unknown) differences.push({case: name, opcode: '', what: '本家だけにある文字', ours: '', theirs: JSON.stringify(text)});
  for (const ours of report.blocks) {
    const theirs = reference.blocks[ours.id];
    const note = (what, a, b) => differences.push({case: name, opcode: ours.opcode, id: ours.id, what, ours: JSON.stringify(a), theirs: JSON.stringify(b)});
    if (!theirs) {
      // チェックボックスに置き換えた入力の中身は本家側に作らない。
      const hidden = report.blocks.some(block => block.rows.some(row => row.inline?.some(token => token.checkbox && block.inputs[token.name] === ours.id)));
      if (!hidden) note('本家に組めない', ours.opcode, null);
      continue;
    }
    compared += 1;
    // これらは本家では入力の既定値だけに使う影ブロックで、単体のブロックにはならない。
    // 1zengine が非影として書くと白地に白文字になっても、本家側へ同じ不正な XML を組むだけでは気付けない。
    if (['math_number', 'math_positive_number', 'math_whole_number', 'math_integer', 'text', 'colour_picker'].includes(ours.opcode) && !ours.shadow) {
      note('影でない入力ブロック', ours.shadow, true);
    }
    const numbers = (what, a, b) => {
      if (a.length !== b.length || a.some((value, index) => b[index] !== null && !near(value, b[index]))) note(what, a, b);
    };
    const value = (what, a, b) => { if (a !== b) note(what, a, b); };
    numbers('位置', ours.at, theirs.at);
    numbers('大きさ', ours.size, theirs.size);
    value('塗り', ours.fill, theirs.fill);
    value('縁', ours.stroke, theirs.stroke);
    const texts = ours.texts.filter(item => item.text && item.text !== '✓');
    value('文字の数', texts.length, theirs.texts.length);
    texts.forEach((item, index) => {
      const other = theirs.texts[index];
      if (!other) return;
      value('文字', item.text.replace(/\s/g, ' '), other.text);
      numbers('文字の中心', [item.center[0]], [other.center[0]]);
      value('文字の色', item.color, other.color);
      numbers('文字の大きさ', [item.size], [other.fontSize]);
    });
    value('編集欄の数', ours.editors.length, theirs.editors.length);
    ours.editors.forEach((item, index) => {
      const other = theirs.editors[index];
      if (!other) return;
      value('編集欄の名前', item.name, other.name);
      numbers('編集欄', item.rect, other.rect);
    });
    value('箱の数', ours.boxes.length, theirs.boxes.length);
    ours.boxes.forEach((item, index) => {
      const other = theirs.boxes[index];
      if (!other) return;
      numbers('箱', item.rect, other.rect);
      value('箱の塗り', item.fill, other.fill);
      value('箱の縁', item.stroke ?? null, other.stroke);
    });
    value('空の入力の数', ours.empty.length, theirs.empty.length);
    ours.empty.forEach((item, index) => {
      const other = theirs.empty[index];
      if (!other) return;
      numbers('空の入力', item.rect, other.rect);
      value('空の入力の塗り', item.fill, other.fill);
    });
    const colours = ours.rows.flatMap(row => row.inline ?? []).filter(token => token.kind === 'field_colour_slider');
    colours.forEach((token, index) => {
      const other = reference.blocks[`${ours.id}/${token.name}`];
      const swatch = ours.swatches[index];
      if (!other || !swatch) { note('色の欄', swatch ?? null, other ?? null); return; }
      numbers('色の欄', swatch.rect, [other.at[0] - theirs.at[0], other.at[1] - theirs.at[1], ...other.size]);
      value('色の欄の塗り', swatch.fill, other.fill);
      value('色の欄の縁', swatch.stroke, other.stroke);
    });
  }
}
await browser.close();

// 同じ原因の差をまとめて読めるように、種類とブロックごとに数えて例を1つずつ出す。
const groups = new Map();
for (const item of differences) {
  const key = `${item.what}\t${item.opcode}`;
  const group = groups.get(key) ?? {...item, count: 0};
  group.count += 1;
  groups.set(key, group);
}
const rows = [...groups.values()].sort((a, b) => b.count - a.count);
const escape = text => String(text).replace(/\|/g, '\\|').slice(0, 160);
const summary = [
  `## ブロックの見た目の一致`,
  '',
  `${compared} 個のブロックを本家と比べ、違いは ${differences.length} 件（${rows.length} 種類）。`,
  '',
  ...(rows.length ? ['| 違い | ブロック | 件数 | 1zengine | 本家 | 例 |', '|---|---|---:|---|---|---|',
    ...rows.slice(0, 200).map(row => `| ${row.what} | ${row.opcode} | ${row.count} | ${escape(row.ours)} | ${escape(row.theirs)} | ${escape(row.case)} ${row.id ?? ''} |`)] : []),
  '',
].join('\n');
fs.writeFileSync(path.join(args.out, 'summary.md'), summary);
fs.writeFileSync(path.join(args.out, 'differences.json'), JSON.stringify(differences, null, 1));
console.log(summary);
if (!compared || differences.length) process.exit(1);
