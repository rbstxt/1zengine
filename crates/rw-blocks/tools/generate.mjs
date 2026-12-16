// Extract data from the Scratch Blocks (MIT Media Lab and Google, Apache-2.0)
// and TurboWarp scratch-gui (GPL-3.0) checkouts. No browser or npm install needed.
import {cpSync, mkdirSync, readFileSync, readdirSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {homedir} from 'node:os';
import {fileURLToPath} from 'node:url';
import {createContext, runInContext} from 'node:vm';

const root = process.argv[2] ?? join(homedir(), '.t3/projects/rustwarp/reference');
const out = fileURLToPath(new URL('../data/', import.meta.url));
const read = path => readFileSync(join(root, path), 'utf8');
const blocks = {};
const messages = {};
const Blockly = {
    Blocks: blocks,
    Msg: messages,
    Categories: new Proxy({}, {get: (_, name) => name}),
    Colours: new Proxy({}, {
        get: (_, name) => name === 'textField' ? '$textField' : new Proxy({}, {get: (_, key) => `$${name}.${key}`})
    }),
    ScratchBlocks: {ProcedureUtils: {}, VerticalExtensions: {}}, Constants: {Data: {}, Procedures: {}},
    ScratchMsgs: {translate: (key, fallback) => key ? `%{BKY_${key}}` : fallback},
    OUTPUT_SHAPE_HEXAGONAL: 1, OUTPUT_SHAPE_ROUND: 2, OUTPUT_SHAPE_SQUARE: 3,
    mainWorkspace: {options: {pathToMedia: ''}},
    Extensions: {register() {}, registerMixin() {}},
    VerticalFlyout: {}, FlyoutExtensionCategoryHeader: {}, FieldNote: {},
    scratchBlocksUtils: {}, utils: {},
    FieldDropdown: function (options) { this.options = options.call(this); }
};
const context = createContext({Blockly, Math: Object.assign(Object.create(Math), {random: () => 0.5}), goog: {provide() {}, require() {}}});
const execute = (source, filename) => runInContext(source, context, {filename});
const load = path => execute(read(path), path);
load('scratch-blocks/msg/messages.js');
load('scratch-blocks/msg/js/en.js');
Blockly.Msg = new Proxy(messages, {
    get(target, prop) {
        if (typeof prop === 'string' && prop !== 'toJSON') {
            return `%{BKY_${prop}}`;
        }
        return target[prop];
    }
});
for (const directory of ['blocks_common', 'blocks_vertical']) {
    for (const file of readdirSync(join(root, 'scratch-blocks', directory)).sort()) {
        if (file.endsWith('.js') && file !== 'default_toolbox.js') {
            load(`scratch-blocks/${directory}/${file}`);
        }
    }
}

const override = read('scratch-gui/src/lib/blocks.js');
const menuKinds = {};
const overrides = [...override.matchAll(/ScratchBlocks\.Blocks\.(\w+)\.init = function \(\) \{([\s\S]*?)^    \};/gm)];
for (const [, opcode, body] of overrides) {
    const menu = body.match(/jsonFor(?:HatBlockMenu|MenuBlock)\(\s*(?:ScratchBlocks\.Msg\.\w+,\s*)?'\w+',\s*(\w+)/);
    if (menu) menuKinds[opcode] = menu[1];
}
menuKinds.sensing_of = 'properties';
const dummyTarget = {
    sprite: {sounds: [], name: 'Sprite1'}, getCostumes: () => [],
    isStage: false, isOriginal: true, variables: {}, lookupVariableById: () => null
};
const runtime = {
    editingTarget: dummyTarget,
    runtime: {targets: [], flyoutBlocks: {_blocks: {}}, getTargetForStage: () => null}
};
context.LazyScratchBlocks = {get: () => Blockly, isLoaded: () => false};
context.runtime = runtime;
execute(override.replace(/^import .*;$/gm, '').replace('export default function', '(function') +
    ')(runtime);', 'scratch-gui/src/lib/blocks.js');

function capture(opcode, block) {
    let json = {};
    const args = [];
    const instance = {
        id: opcode, type: opcode,
        workspace: {enableProcedureReturns() {}},
        jsonInit(value) { json = value; },
        appendDummyInput() { return this; },
        appendField(field, name) {
            args.push(typeof field === 'string' ? field : {type: 'field_dropdown', name, options: field.options});
            return this;
        },
        setColour(primary, secondary, tertiary, quaternary) {
            Object.assign(json, {colour: primary, colourSecondary: secondary, colourTertiary: tertiary,
                colourQuaternary: quaternary});
        },
        setPreviousStatement(enabled) { if (enabled) json.previousStatement = null; },
        setNextStatement(enabled) { if (enabled) json.nextStatement = null; },
        getInput() { return this; },
        setCheck() { return this; },
        setShadow() {},
        setCategory(category) { json.category = category; },
        setOutputShape(shape) { json.outputShape = shape; },
        setOutput(enabled, check) { if (enabled) json.output = check ?? null; },
        setInputsInline() {},
        updateDisplay_() {}
    };
    for (const key of Object.keys(block)) {
        if (!(key in instance)) instance[key] = typeof block[key] === 'function' ? () => {} : block[key];
    }
    block.init.call(instance);
    if (args.length) {
        const fields = [];
        json.message0 = args.map(arg => typeof arg === 'string' ? arg : `%${fields.push(arg)}`).join(' ');
        json.args0 = fields;
    }
    if (!Object.keys(json).length) {
        throw new Error(`No JSON definition captured for ${opcode}`);
    }
    if (menuKinds[opcode]) {
        for (const key of Object.keys(json)) {
            if (!key.startsWith('args')) continue;
            for (const arg of json[key]) {
                if (typeof arg.options === 'function') {
                    arg.dynamicMenu = menuKinds[opcode];
                    try { arg.options = arg.options().filter(([label]) => label); }
                    catch { arg.options = []; }
                }
            }
        }
    }
    return json;
}
const definitions = Object.fromEntries(Object.entries(blocks).filter(([, block]) => block.init)
    .sort(([a], [b]) => a.localeCompare(b)).map(([opcode, block]) => [opcode, capture(opcode, block)]));

const themeDir = 'scratch-gui/src/lib/themes';
function palette(path) {
    return execute(`(() => {${read(`${themeDir}/${path}.js`).replace(/^import .*;$/gm, '').split(/\nconst extensions|\nexport /)[0]}
        return blockColors;
    })()`, path);
}
const palettes = {};
for (const mode of ['light', 'dark']) {
    for (const accent of ['red', 'purple', 'blue', 'rainbow']) {
        for (const blocks of ['three', 'dark', 'high-contrast']) {
            palettes[`${mode}-${accent}-${blocks}`] = {
                ...palette('blocks/three'), ...palette(`blocks/${blocks}`),
                ...palette(`gui/${mode}`), ...palette(`accent/${accent}`)
            };
        }
    }
}
context.defaultBlockColors = palette('blocks/three');
context.LazyScratchBlocks = {get: () => Blockly, isLoaded: () => true};
const toolbox = read('scratch-gui/src/lib/make-toolbox-xml.js')
    .replace(/^import .*;$/gm, '').replace('export default makeToolboxXML;', '');
execute(toolbox, 'scratch-gui/src/lib/make-toolbox-xml.js');

function save(file, data) {
    writeFileSync(join(out, file), JSON.stringify(data, null, 2) + '\n');
}
mkdirSync(out, {recursive: true});
save('definitions.json', definitions);
save('palettes.json', palettes);
save('messages.json', messages);
for (const [name, stage, initial] of [['sprite', false, false], ['stage', true, false], ['initial', true, true]]) {
    const source = execute(
        `makeToolboxXML(${initial}, ${stage}, '@TARGET@', [], '@COSTUME@', '@BACKDROP@', '@SOUND@')`, name);
    writeFileSync(join(out, `toolbox-${name}.xml`), source.trim().replace(/[ \t]+$/gm, '') + '\n');
}
mkdirSync(join(out, 'media'), {recursive: true});
const media = ['comment-arrow-down.svg', 'comment-arrow-up.svg', 'delete-x.svg',
    'dropdown-arrow-dark.svg', 'dropdown-arrow.svg', 'eyedropper.svg', 'green-flag.svg', 'repeat.svg',
    'rotate-left.svg', 'rotate-right.svg', 'status-not-ready.svg', 'status-ready.svg',
    'zoom-in.svg', 'zoom-out.svg', 'zoom-reset.svg', 'extensions/microbit-block-icon.svg',
    'extensions/music-block-icon.svg', 'extensions/pen-block-icon.svg', 'extensions/wedo2-block-icon.svg',
    'icons/remove.svg'];
mkdirSync(join(out, 'media/extensions'), {recursive: true});
mkdirSync(join(out, 'media/icons'), {recursive: true});
for (const file of media) cpSync(join(root, 'scratch-blocks/media', file), join(out, 'media', file));

// The dark GUI applies invert(100%) to the zoom control images.
for (const name of ['zoom-in', 'zoom-out', 'zoom-reset']) {
    const svg = read(`scratch-blocks/media/${name}.svg`);
    const inverted = svg.replace(/#([0-9a-f]{6}|[0-9a-f]{3})\b/gi, (_, color) => {
        const rgb = color.length === 3 ? [...color].map(ch => ch.repeat(2)).join('') : color;
        return `#${(0xffffff ^ parseInt(rgb, 16)).toString(16).padStart(6, '0')}`;
    });
    writeFileSync(join(out, 'media', `${name}-dark.svg`), inverted);
}
