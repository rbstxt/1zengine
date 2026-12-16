#!/usr/bin/env node

/**
 * Generates the compact translation tables embedded by `rw-i18n`.
 *
 * Sources (all upstream GPL/BSD code, see NOTICE in this directory):
 *  - scratch-gui's JSX (`id=` / `defaultMessage=` site analysis) for the set of
 *    message ids that the editor can actually ask for;
 *  - `@turbowarp/scratch-l10n` (`locales/editor-msgs.js`, `src/supported-locales.js`)
 *    for TurboWarp's pruned editor translations, locale names and RTL flags;
 *  - the `scratch-l10n` monorepo package (`editor/{interface,extensions,paint-editor}/<locale>.json`)
 *    for the full translations of ids that TurboWarp's pruned bundle dropped;
 *  - `scratch-gui/src/lib/tw-translations/generated-translations.json` for TurboWarp-only
 *    strings (the `tw.*` ids);
 *  - `scratch-blocks/msg/scratch_msgs.js` for block labels (`blocks` namespace);
 *  - `scratch-gui/src/addons/addons-l10n/*.json` and `addons-l10n-settings/*.json`
 *    for addon strings (`addons` namespace), with English addon names, settings
 *    labels and descriptions taken from each addon's `_manifest_entry.js`.
 *
 * Usage:
 *   node tools/gen.mjs [--reference DIR] [--l10n DIR] [--upstream DIR]
 *   node tools/gen.mjs --rebrand-only
 *
 * Without flags the reference checkout is found at $RUSTWARP_REFERENCE,
 * `../../../reference` or the standard TurboWarp checkout. Missing npm packages
 * are fetched once with `npm pack` into `tools/.cache/` (git-ignored); the packed
 * data is committed under `data/`, so building RustWarp never needs npm.
 *
 * Every extracted value goes through `applyBranding()` (see below) before it is
 * written: RustWarp is a Rust rewrite and must not present itself as TurboWarp
 * in user-visible text. `--rebrand-only` re-applies that step to the committed
 * tables in place, so branding fixes never drag in unrelated translation drift
 * (and never need the reference checkout or npm).
 *
 * Output format (all integers little-endian):
 *   keys.bin:    u32 count, then per key: u16 byte_len, UTF-8 bytes.
 *   <locale>.bin: u32 count, then per entry: u16 key_index, u16 byte_len, UTF-8 bytes.
 * Keys are sorted (so the key index is also the binary-search rank) and entries
 * within a locale are sorted by key_index. Values identical to English are
 * omitted for non-English locales and resolved through the English table.
 */

import {execFileSync} from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import {fileURLToPath} from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CRATE = path.resolve(HERE, '..');
const CACHE = path.join(HERE, '.cache');
const DATA = path.join(CRATE, 'data');
const SRC = path.join(CRATE, 'src');

const args = process.argv.slice(2);
const flag = (name) => {
    const i = args.indexOf(name);
    return i === -1 ? undefined : args[i + 1];
};
const hasFlag = (name) => args.includes(name);

function fail(message) {
    console.error(`gen.mjs: ${message}`);
    process.exit(1);
}

function exists(p) {
    try {
        fs.accessSync(p);
        return true;
    } catch {
        return false;
    }
}

function findReference() {
    const candidates = [
        flag('--reference'),
        process.env.RUSTWARP_REFERENCE,
        path.resolve(CRATE, '../../../reference'),
        path.resolve(CRATE, '../../../../../projects/rustwarp/reference'),
        '/Users/dia/.t3/projects/rustwarp/reference'
    ].filter(Boolean);
    const found = candidates.find((p) => exists(path.join(p, 'scratch-gui', 'src')));
    if (!found) fail(`scratch-gui reference checkout not found (tried ${candidates.join(', ')})`);
    return found;
}

/**
 * Returns the extracted package directory for `name` at `version`, fetching it
 * with npm pack on first use.
 */
function npmPackage(name, version, dirName) {
    const dir = path.join(CACHE, dirName, 'package');
    if (exists(path.join(dir, 'package.json'))) return dir;
    fs.mkdirSync(path.join(CACHE, dirName), {recursive: true});
    const scratch = path.join(CACHE, dirName);
    console.log(`fetching ${name}@${version} …`);
    const tarball = execFileSync('npm', ['pack', `${name}@${version}`, '--pack-destination', scratch], {
        encoding: 'utf8'
    }).trim().split('\n').pop();
    execFileSync('tar', ['-xzf', path.join(scratch, tarball), '-C', scratch], {stdio: 'inherit'});
    if (!exists(path.join(dir, 'package.json'))) fail(`${name} did not unpack into ${dir}`);
    return dir;
}

function readJson(file) {
    return JSON.parse(fs.readFileSync(file, 'utf8'));
}

/** Loads a JS file that ends in `export default <expr>;` (scratch-l10n bundles). */
function loadDefaultExport(file) {
    const source = fs.readFileSync(file, 'utf8');
    const json = source
        .replace(/^\s*\/\/ GENERATED FILE:\s*/, '')
        .replace(/^\s*export default\s*/, '')
        .replace(/;\s*$/, '');
    return JSON.parse(json);
}

/** Evaluates supported-locales.js in a sandbox to get locale order, names and RTL list. */
function loadSupportedLocales(file) {
    const source = fs.readFileSync(file, 'utf8').replace(/export\s*\{[^}]*\};?\s*$/, '');
    const sandbox = {};
    vm.runInNewContext(`${source}\n__result = {locales, rtlLocales};`, sandbox, {filename: file});
    return sandbox.__result;
}

/** Parses the JSON object literal out of an addon's generated `_manifest_entry.js`. */
function loadManifest(file) {
    const source = fs.readFileSync(file, 'utf8');
    const start = source.indexOf('{', source.indexOf('const manifest'));
    if (start === -1) fail(`no manifest object in ${file}`);
    let depth = 0;
    let inString = false;
    let escaped = false;
    for (let i = start; i < source.length; i++) {
        const c = source[i];
        if (inString) {
            if (escaped) escaped = false;
            else if (c === '\\') escaped = true;
            else if (c === '"') inString = false;
            continue;
        }
        if (c === '"') inString = true;
        else if (c === '{') depth++;
        else if (c === '}' && --depth === 0) return JSON.parse(source.slice(start, i + 1));
    }
    return fail(`unterminated manifest object in ${file}`);
}

/** Evaluates scratch-blocks' generated per-locale label bundle. */
function loadBlockMessages(file) {
    const source = fs.readFileSync(file, 'utf8');
    const sandbox = {Blockly: {ScratchMsgs: {locales: {}}}};
    vm.createContext(sandbox);
    vm.runInContext(
        source.replace(/^goog\..*$/gm, '').replace(/^'use strict';?$/m, ''),
        sandbox,
        {filename: file}
    );
    return sandbox.Blockly.ScratchMsgs.locales;
}

/** Collects every react-intl id referenced from scratch-gui (addons have their own namespace). */
function collectGuiIds(guiSrc) {
    const ids = new Set();
    const walk = (dir) => {
        for (const entry of fs.readdirSync(dir, {withFileTypes: true})) {
            const p = path.join(dir, entry.name);
            if (entry.isDirectory()) {
                if (entry.name !== 'node_modules' && entry.name !== 'addons') walk(p);
            } else if (/\.(jsx?|mjs)$/.test(entry.name)) {
                const source = fs.readFileSync(p, 'utf8');
                for (const m of source.matchAll(/\bid:\s*(['"])([A-Za-z0-9_.@/-]+)\1/g)) ids.add(m[2]);
                for (const m of source.matchAll(/\bid=(['"])([A-Za-z0-9_.@/-]+)\1/g)) ids.add(m[2]);
            }
        }
    };
    walk(guiSrc);
    return ids;
}

function writeFile(file, bytes) {
    fs.mkdirSync(path.dirname(file), {recursive: true});
    fs.writeFileSync(file, bytes);
}

// ---------------------------------------------------------------------------
// Branding
// ---------------------------------------------------------------------------

/**
 * Product name substitutions applied to every user-visible string.
 *
 * RustWarp reuses TurboWarp's translations and addon catalog, but its UI must
 * not present itself as TurboWarp, so strings that name the editor become
 * RustWarp. "TurboWarp Packager" is the one exception: it is a different
 * product, and its link must keep working.
 *
 * Only the editor name is substituted. Host names (`extensions.turbowarp.org`,
 * `docs.turbowarp.org`, `https://turbowarp.org/`) are lowercase and stay
 * untouched because they are real links to TurboWarp services RustWarp uses.
 * The "not affiliated with TurboWarp" disclaimers are Rust copy in the About
 * modal (`crates/rw-gui/src/modals/dialogs.rs`), not translation data.
 *
 * Keep in sync with `APP_NAME` in `src/lib.rs` and the test
 * `no_turbowarp_branding_in_visible_messages`.
 */
export const BRANDING_EXCEPTIONS = ['TurboWarp Packager'];

export function applyBranding(value) {
    if (typeof value !== 'string' || !value.includes('TurboWarp')) return value;
    let out = value;
    // Protect the exceptions behind sentinels so the blanket pass cannot touch them.
    const protectedSpans = [];
    for (const exception of BRANDING_EXCEPTIONS) {
        out = out.replaceAll(exception, () => {
            protectedSpans.push(exception);
            return `\u0000${protectedSpans.length - 1}\u0000`;
        });
    }
    out = out.replaceAll('TurboWarp', 'RustWarp');
    return out.replace(/\u0000(\d+)\u0000/g, (_, index) => protectedSpans[Number(index)]);
}

function u16(value) {
    const buffer = Buffer.alloc(2);
    buffer.writeUInt16LE(value);
    return buffer;
}

function u32(value) {
    const buffer = Buffer.alloc(4);
    buffer.writeUInt32LE(value);
    return buffer;
}

function stringParts(value) {
    const bytes = Buffer.from(value, 'utf8');
    if (bytes.length > 0xffff) fail(`translation longer than 65535 bytes: ${value.slice(0, 40)}…`);
    return [u16(bytes.length), bytes];
}

function writeKeys(keys) {
    const parts = [u32(keys.length)];
    for (const key of keys) {
        const bytes = Buffer.from(key, 'utf8');
        if (bytes.length > 0xffff) fail(`message id longer than 65535 bytes: ${key}`);
        parts.push(u16(bytes.length), bytes);
    }
    return Buffer.concat(parts);
}

function writeLocale(entries, keyIndex) {
    const rows = [];
    for (const [key, value] of entries) {
        const index = keyIndex.get(key);
        if (index === undefined) fail(`internal: missing key ${key}`);
        rows.push([index, applyBranding(value)]);
    }
    rows.sort((a, b) => a[0] - b[0]);
    const parts = [u32(rows.length)];
    for (const [index, value] of rows) {
        parts.push(u16(index), ...stringParts(value));
    }
    return Buffer.concat(parts);
}

function rustString(value) {
    let out = '"';
    for (const char of value) {
        const code = char.codePointAt(0);
        if (char === '"') out += '\\"';
        else if (char === '\\') out += '\\\\';
        else if (char === '\n') out += '\\n';
        else if (char === '\r') out += '\\r';
        else if (char === '\t') out += '\\t';
        else if (code < 0x20) out += `\\u{${code.toString(16)}}`;
        else out += char;
    }
    return `${out}"`;
}

function writeRustArray(name, values) {
    const lines = values.map((v) => `    ${v},`).join('\n');
    return `pub(crate) static ${name}: &[&[u8]] = &[\n${lines}\n];\n`;
}

// ---------------------------------------------------------------------------
// --rebrand-only: re-apply applyBranding() to the committed tables
// ---------------------------------------------------------------------------

function readTableBlob(file) {
    const bytes = fs.readFileSync(file);
    let offset = 0;
    const count = bytes.readUInt32LE(offset);
    offset += 4;
    const rows = [];
    for (let i = 0; i < count; i++) {
        const index = bytes.readUInt16LE(offset);
        offset += 2;
        const length = bytes.readUInt16LE(offset);
        offset += 2;
        rows.push([index, bytes.toString('utf8', offset, offset + length)]);
        offset += length;
    }
    return rows;
}

function writeTableBlob(rows) {
    const parts = [u32(rows.length)];
    for (const [index, value] of rows) parts.push(u16(index), ...stringParts(value));
    return Buffer.concat(parts);
}

/**
 * Rewrites the committed `data/` tables with the current branding rules.
 *
 * Translations are regenerated from upstream packages, which move independently
 * of RustWarp's branding: a full `gen.mjs` run would also pull in every unrelated
 * upstream translation change. This mode touches only strings that still name
 * TurboWarp, so a branding fix stays a small, reviewable diff.
 */
function rebrandOnly() {
    let changedRows = 0;
    let changedFiles = 0;
    const bytes = {};
    for (const namespace of ['gui', 'blocks', 'addons']) {
        const dir = path.join(DATA, namespace);
        if (!exists(dir)) continue;
        bytes[namespace] = 0;
        for (const name of fs.readdirSync(dir)) {
            if (!name.endsWith('.bin') || name === 'keys.bin') continue;
            const file = path.join(dir, name);
            const rows = readTableBlob(file);
            let changed = false;
            const rebranded = rows.map(([index, value]) => {
                const next = applyBranding(value);
                if (next !== value) {
                    changed = true;
                    changedRows++;
                }
                return [index, next];
            });
            if (changed) {
                changedFiles++;
                writeFile(file, writeTableBlob(rebranded));
            }
            bytes[namespace] += fs.statSync(file).size;
        }
    }
    // Keep the recorded payload sizes truthful when only the branding changed.
    const sourcesFile = path.join(DATA, 'sources.json');
    if (changedRows > 0 && exists(sourcesFile)) {
        const sources = readJson(sourcesFile);
        sources.bytes = {
            gui: bytes.gui,
            blocks: bytes.blocks,
            addons: bytes.addons,
            // Same formula as the full run: payload bytes plus one byte per id.
            total: bytes.gui + bytes.blocks + bytes.addons
                + sources.guiIds + sources.blockIds + sources.addonIds
        };
        writeFile(sourcesFile, `${JSON.stringify(sources, null, 2)}\n`);
    }
    console.log(`rebrand: ${changedRows} messages in ${changedFiles} tables now say RustWarp`);
}

if (hasFlag('--rebrand-only')) {
    rebrandOnly();
    process.exit(0);
}

// ---------------------------------------------------------------------------

/**
 * TurboWarp's 4 custom-reporter block strings (`containers/blocks.jsx`):
 * injected into `ScratchBlocks.Msg` from `tw-translations` at runtime.
 */
const TW_BLOCK_KEYS = [
    ['PROCEDURES_RETURN', 'tw.blocks.PROCEDURES_RETURN', 'return %1', (v) => v.replaceAll('{v}', '%1')],
    ['PROCEDURES_TO_REPORTER', 'tw.blocks.PROCEDURES_TO_REPORTER', 'Change To Reporter', (v) => v],
    ['PROCEDURES_TO_STATEMENT', 'tw.blocks.PROCEDURES_TO_STATEMENT', 'Change To Statement', (v) => v],
    ['PROCEDURES_DOCS', 'tw.blocks.PROCEDURES_DOCS', 'How to use return', (v) => v]
];

function buildBlockTables(locales, blockMessages, twTranslations) {
    const blocksEn = new Map(Object.entries(blockMessages.en));
    for (const [key, , enDefault] of TW_BLOCK_KEYS) {
        blocksEn.set(key, enDefault);
    }
    const blocks = new Map();
    for (const {code, file} of locales) {
        const table = new Map(Object.entries(blockMessages[code] || {}));
        const tw = code === 'es-419'
            ? {...(twTranslations.es || {}), ...(twTranslations[file] || {})}
            : (twTranslations[file] || twTranslations[code] || {});
        for (const [key, twId, enDefault, transform] of TW_BLOCK_KEYS) {
            if (code === 'en') {
                table.set(key, enDefault);
            } else if (typeof tw[twId] === 'string' && tw[twId].length > 0) {
                table.set(key, transform(tw[twId]));
            }
        }
        blocks.set(code, table);
    }
    return {blocksEn, blocks};
}

const reference = findReference();
const guiSrc = path.join(reference, 'scratch-gui', 'src');
const blockMessages = loadBlockMessages(path.join(reference, 'scratch-blocks', 'msg', 'scratch_msgs.js'));
const twTranslations = readJson(path.join(guiSrc, 'lib', 'tw-translations', 'generated-translations.json'));

if (hasFlag('--blocks-only')) {
    const dataRsPath = path.join(SRC, 'data.rs');
    const dataRs = fs.readFileSync(dataRsPath, 'utf8');
    const locales = [...dataRs.matchAll(/LocaleMeta \{ code: "([^"]+)",(?: file: "([^"]+)",)? name: "([^"]+)", rtl: (true|false) \}/g)]
        .map((m) => ({code: m[1], file: m[2] || m[1].toLowerCase(), name: m[3], rtl: m[4] === 'true'}));
    if (locales.length === 0) fail('no locales found in src/data.rs');

    const {blocksEn, blocks} = buildBlockTables(locales, blockMessages, twTranslations);
    for (const locale of locales) {
        if (locale.code === 'en') continue;
        const table = blocks.get(locale.code);
        for (const [id, value] of table) {
            if (blocksEn.get(id) === value) table.delete(id);
        }
    }
    const keySet = new Set(blocksEn.keys());
    for (const messages of blocks.values()) for (const id of messages.keys()) keySet.add(id);
    const blockKeys = [...keySet].sort();
    const blockKeyIndex = new Map(blockKeys.map((key, i) => [key, i]));

    fs.rmSync(path.join(DATA, 'blocks'), {recursive: true, force: true});
    writeFile(path.join(DATA, 'blocks', 'keys.bin'), writeKeys(blockKeys));
    writeFile(path.join(DATA, 'blocks', 'en.bin'), writeLocale(blocksEn, blockKeyIndex));

    let blockBytes = 0;
    for (const locale of locales) {
        const b = writeLocale(blocks.get(locale.code), blockKeyIndex);
        writeFile(path.join(DATA, 'blocks', `${locale.file}.bin`), b);
        blockBytes += b.length;
    }

    const updatedDataRs = dataRs.replace(/\b\d+ block ids\b/, `${blockKeys.length} block ids`);
    writeFile(dataRsPath, updatedDataRs);

    const sourcesPath = path.join(DATA, 'sources.json');
    if (exists(sourcesPath)) {
        const sources = readJson(sourcesPath);
        sources.blockIds = blockKeys.length;
        sources.bytes.blocks = blockBytes;
        sources.bytes.total = sources.bytes.gui + blockBytes + sources.bytes.addons +
            sources.guiIds + blockKeys.length + sources.addonIds;
        writeFile(sourcesPath, `${JSON.stringify(sources, null, 2)}\n`);
    }
    console.log(`blocks: ${blockKeys.length} ids across ${locales.length} locales, ${(blockBytes / 1024).toFixed(0)} KiB`);
    process.exit(0);
}

const twDir = flag('--l10n') || process.env.SCRATCH_L10N_DIR ||
    npmPackage('@turbowarp/scratch-l10n', '3.1001.202405101234', 'turbowarp-scratch-l10n');
const upstreamDir = flag('--upstream') || process.env.SCRATCH_L10N_UPSTREAM_DIR ||
    npmPackage('scratch-l10n', '6.2.16', 'scratch-l10n');

const twVersion = readJson(path.join(twDir, 'package.json')).version;
const upstreamVersion = readJson(path.join(upstreamDir, 'package.json')).version;

const supported = loadSupportedLocales(path.join(twDir, 'src', 'supported-locales.js'));
const locales = Object.keys(supported.locales).map((code) => ({
    code,
    file: code.toLowerCase(),
    name: supported.locales[code].name,
    rtl: supported.rtlLocales.includes(code)
}));
const rtl = new Set(supported.rtlLocales);

const packageMessages = loadDefaultExport(path.join(twDir, 'locales', 'editor-msgs.js'));
const addonDir = path.join(guiSrc, 'addons', 'addons-l10n');
const twUsedIds = readJson(path.join(twDir, 'scripts', 'tw-all-used-ids.json'));

// The gui namespace: all ids scratch-gui's JSX can reference, plus everything
// TurboWarp's own l10n bundle knows about.
const usedIds = collectGuiIds(guiSrc);
for (const id of Object.keys(packageMessages.en)) usedIds.add(id);
for (const id of Object.keys(twTranslations).flatMap((locale) => Object.keys(twTranslations[locale]))) {
    usedIds.add(id);
}
for (const id of twUsedIds) usedIds.add(id);

// English defaults: scratch-l10n's canonical editor strings, overlaid with
// TurboWarp's pruned bundle (which is generated from the fork's own sources).
const guiEn = new Map();
for (const component of ['interface', 'extensions', 'paint-editor']) {
    const file = path.join(upstreamDir, 'editor', component, 'en.json');
    if (!exists(file)) fail(`missing ${file} (is the scratch-l10n package complete?)`);
    for (const [id, value] of Object.entries(readJson(file))) {
        if (usedIds.has(id)) guiEn.set(id, value);
    }
}
for (const [id, value] of Object.entries(packageMessages.en)) {
    if (usedIds.has(id)) guiEn.set(id, value);
}

const gui = new Map();
for (const {code, file} of locales) {
    const messages = new Map();
    for (const component of ['interface', 'extensions', 'paint-editor']) {
        const base = path.join(upstreamDir, 'editor', component);
        const localeFile = [path.join(base, `${code}.json`), path.join(base, `${file}.json`)]
            .find(exists);
        if (!localeFile) continue;
        for (const [id, value] of Object.entries(readJson(localeFile))) {
            if (usedIds.has(id)) messages.set(id, value);
        }
    }
    for (const [id, value] of Object.entries(packageMessages[code] || {})) {
        if (usedIds.has(id)) messages.set(id, value);
    }
    for (const [id, value] of Object.entries(twTranslations[file] || twTranslations[code] || {})) {
        if (usedIds.has(id)) messages.set(id, value);
    }
    if (code === 'es-419') {
        // TurboWarp reuses its `es` translations for `es-419` (src/lib/tw-translations).
        for (const [id, value] of Object.entries(twTranslations.es || {})) {
            if (usedIds.has(id)) messages.set(id, value);
        }
    }
    gui.set(code, messages);
}

// English is its own table for the gui namespace (block/addon lookups have no
// call-site default). Non-English values identical to English are dropped and
// resolved through the English table at runtime.
const {blocksEn, blocks} = buildBlockTables(locales, blockMessages, twTranslations);

const addonEn = new Map(Object.entries(readJson(path.join(addonDir, 'en.json'))));
const addonSettingsDir = path.join(guiSrc, 'addons', 'addons-l10n-settings');
const addonRoot = path.join(guiSrc, 'addons', 'addons');

// English for addon settings/name/description lives in each addon's manifest,
// not in a JSON bundle (Scratch Addons uses the manifest as the en source).
for (const addon of fs.readdirSync(addonRoot)) {
    const manifestFile = path.join(addonRoot, addon, '_manifest_entry.js');
    if (!exists(manifestFile)) continue;
    const manifest = loadManifest(manifestFile);
    const add = (key, value) => {
        if (typeof value === 'string' && value.length > 0) addonEn.set(`${addon}/${key}`, value);
    };
    add('@name', manifest.name);
    add('@description', manifest.description);
    for (const info of manifest.info || []) add(`@info-${info.id}`, info.text);
    for (const setting of manifest.settings || []) {
        add(`@settings-name-${setting.id}`, setting.name);
        add(`@settings-description-${setting.id}`, setting.description);
        for (const value of setting.potentialValues || []) {
            add(`@settings-select-${setting.id}-${value.id}`, value.name);
        }
    }
    for (const preset of manifest.presets || []) {
        add(`@preset-name-${preset.id}`, preset.name);
        add(`@preset-description-${preset.id}`, preset.description);
    }
}

/** Scratch Addons falls back to the base language before using English. */
function addonLocaleFile(dir, code) {
    const base = code.split('-')[0];
    const exact = path.join(dir, `${code}.json`);
    const fallback = path.join(dir, `${base}.json`);
    return {exact: exists(exact) ? exact : undefined, fallback: exists(fallback) ? fallback : undefined};
}

const addons = new Map();
for (const {code} of locales) {
    const messages = new Map();
    if (code === 'en') {
        for (const [id, value] of addonEn) messages.set(id, value);
    } else {
        for (const dir of [addonDir, addonSettingsDir]) {
            const {exact, fallback} = addonLocaleFile(dir, code);
            for (const file of [fallback, exact]) {
                if (!file) continue;
                for (const [id, value] of Object.entries(readJson(file))) messages.set(id, value);
            }
        }
    }
    addons.set(code, messages);
}

function dropEnglishDuplicates(locale, table, english) {
    if (locale.code === 'en') return;
    for (const [id, value] of table) {
        if (english.get(id) === value) table.delete(id);
    }
}

for (const locale of locales) {
    dropEnglishDuplicates(locale, gui.get(locale.code), guiEn);
    dropEnglishDuplicates(locale, blocks.get(locale.code), blocksEn);
    dropEnglishDuplicates(locale, addons.get(locale.code), addonEn);
}

// Localized tables may contain keys English does not know; include them all.
function allKeys(english, table) {
    const keys = new Set(english.keys());
    for (const messages of table.values()) for (const id of messages.keys()) keys.add(id);
    return [...keys].sort();
}

const guiKeys = allKeys(guiEn, gui);
const blockKeys = allKeys(blocksEn, blocks);
const addonKeys = allKeys(addonEn, addons);

const guiKeyIndex = new Map(guiKeys.map((key, i) => [key, i]));
const blockKeyIndex = new Map(blockKeys.map((key, i) => [key, i]));
const addonKeyIndex = new Map(addonKeys.map((key, i) => [key, i]));

fs.rmSync(DATA, {recursive: true, force: true});
writeFile(path.join(DATA, 'gui', 'keys.bin'), writeKeys(guiKeys));
writeFile(path.join(DATA, 'blocks', 'keys.bin'), writeKeys(blockKeys));
writeFile(path.join(DATA, 'addons', 'keys.bin'), writeKeys(addonKeys));
writeFile(path.join(DATA, 'gui', 'en.bin'), writeLocale(guiEn, guiKeyIndex));
writeFile(path.join(DATA, 'blocks', 'en.bin'), writeLocale(blocksEn, blockKeyIndex));
writeFile(path.join(DATA, 'addons', 'en.bin'), writeLocale(addonEn, addonKeyIndex));

let guiBytes = 0;
let blockBytes = 0;
let addonBytes = 0;
for (const locale of locales) {
    const g = writeLocale(gui.get(locale.code), guiKeyIndex);
    const b = writeLocale(blocks.get(locale.code), blockKeyIndex);
    const a = writeLocale(addons.get(locale.code), addonKeyIndex);
    writeFile(path.join(DATA, 'gui', `${locale.file}.bin`), g);
    writeFile(path.join(DATA, 'blocks', `${locale.file}.bin`), b);
    writeFile(path.join(DATA, 'addons', `${locale.file}.bin`), a);
    guiBytes += g.length;
    blockBytes += b.length;
    addonBytes += a.length;
}

const enIndex = locales.findIndex((l) => l.code === 'en');
if (enIndex < 0) fail('scratch-l10n has no en locale');

const header = `// @generated by tools/gen.mjs — do not edit by hand.
//
// Sources:
//   @turbowarp/scratch-l10n ${twVersion}  (editor messages, locale names, RTL)
//   scratch-l10n ${upstreamVersion}       (interface/extensions/paint-editor messages)
//   scratch-blocks msg/scratch_msgs.js  (block labels)
//   scratch-gui addons/addons-l10n/*.json (addon strings)
//
// ${locales.length} locales, ${guiKeys.length} gui ids, ${blockKeys.length} block ids,
// ${addonKeys.length} addon ids.

pub(crate) struct LocaleMeta {
    pub code: &'static str,
    pub file: &'static str,
    pub name: &'static str,
    pub rtl: bool,
}

pub(crate) const EN_INDEX: usize = ${enIndex};

pub(crate) static LOCALES: &[LocaleMeta] = &[
${locales.map((l) => `    LocaleMeta { code: ${rustString(l.code)}, file: ${rustString(l.file)}, name: ${rustString(l.name)}, rtl: ${l.rtl} },`).join('\n')}
];

pub(crate) static GUI_KEYS: &[u8] = include_bytes!("../data/gui/keys.bin");
pub(crate) static GUI_EN: &[u8] = include_bytes!("../data/gui/en.bin");
#[cfg(not(target_arch = "wasm32"))]
pub(crate) static GUI_BLOBS: &[&[u8]] = &[
${locales.map((l) => `    include_bytes!("../data/gui/${l.file}.bin"),`).join('\n')}
];
#[cfg(target_arch = "wasm32")]
pub(crate) static GUI_BLOBS: &[&[u8]] = &[];

pub(crate) static BLOCKS_KEYS: &[u8] = include_bytes!("../data/blocks/keys.bin");
pub(crate) static BLOCKS_EN: &[u8] = include_bytes!("../data/blocks/en.bin");
#[cfg(not(target_arch = "wasm32"))]
pub(crate) static BLOCKS_BLOBS: &[&[u8]] = &[
${locales.map((l) => `    include_bytes!("../data/blocks/${l.file}.bin"),`).join('\n')}
];
#[cfg(target_arch = "wasm32")]
pub(crate) static BLOCKS_BLOBS: &[&[u8]] = &[];

pub(crate) static ADDONS_KEYS: &[u8] = include_bytes!("../data/addons/keys.bin");
pub(crate) static ADDONS_EN: &[u8] = include_bytes!("../data/addons/en.bin");
#[cfg(not(target_arch = "wasm32"))]
pub(crate) static ADDONS_BLOBS: &[&[u8]] = &[
${locales.map((l) => `    include_bytes!("../data/addons/${l.file}.bin"),`).join('\n')}
];
#[cfg(target_arch = "wasm32")]
pub(crate) static ADDONS_BLOBS: &[&[u8]] = &[];
`;

writeFile(path.join(SRC, 'data.rs'), header);

writeFile(path.join(DATA, 'sources.json'), `${JSON.stringify({
    generator: 'crates/rw-i18n/tools/gen.mjs',
    turbowarpScratchL10n: twVersion,
    scratchL10n: upstreamVersion,
    scratchBlocks: 'msg/scratch_msgs.js from the TurboWarp reference checkout',
    scratchGuiAddons: 'src/addons/addons-l10n',
    locales: locales.length,
    guiIds: guiKeys.length,
    blockIds: blockKeys.length,
    addonIds: addonKeys.length,
    bytes: {
        gui: guiBytes,
        blocks: blockBytes,
        addons: addonBytes,
        total: guiBytes + blockBytes + addonBytes + guiKeys.length + blockKeys.length + addonKeys.length
    },
    rtlLocales: [...rtl]
}, null, 2)}\n`);

const total = guiBytes + blockBytes + addonBytes;
console.log(`locales: ${locales.length} (${[...rtl].join(', ')} are RTL)`);
console.log(`gui:    ${guiKeys.length} ids, ${(guiBytes / 1024).toFixed(0)} KiB`);
console.log(`blocks: ${blockKeys.length} ids, ${(blockBytes / 1024).toFixed(0)} KiB`);
console.log(`addons: ${addonKeys.length} ids, ${(addonBytes / 1024).toFixed(0)} KiB`);
console.log(`total:  ${(total / 1024 / 1024).toFixed(2)} MiB of translation data`);
