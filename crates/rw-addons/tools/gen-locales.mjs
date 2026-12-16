#!/usr/bin/env node

/**
 * Regenerates `crates/rw-addons/assets/locales/*.json` from TurboWarp's Scratch
 * Addons translation bundles.
 *
 * `rw-addons` has its own settings UI (addon names, descriptions, setting
 * labels and the `@`-messages used by the editor hooks), so it embeds only the
 * `@`-keys plus their translations. Hand-editing the locale files drifts from
 * upstream and silently drops keys (for example the menu labels that stayed
 * English in a Japanese UI). This script makes the import mechanical.
 *
 * Sources, per locale (all GPL-3.0, see the repository LICENSE):
 *   - reference/scratch-gui/src/addons/addons-l10n/<code>.json
 *   - reference/scratch-gui/src/addons/addons-l10n-settings/<code>.json
 * Both are merged; the bundle takes precedence over the settings bundle, which
 * matches how TurboWarp layers them (`addons.js`). Only keys whose addon is in
 * `web/addons/manifests.json` (the RustWarp catalog) are kept, and only the
 * `/<addon>/@<field>` keys, matching `build.rs`'s filter.
 *
 * The reference checkout is found at $RUSTWARP_REFERENCE, `../../../reference`
 * or the standard TurboWarp checkout. Nothing is fetched from npm.
 *
 * Usage:
 *   node crates/rw-addons/tools/gen-locales.mjs            # rewrite the files
 *   node crates/rw-addons/tools/gen-locales.mjs --check    # fail if out of date
 */

import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CRATE = path.resolve(HERE, '..');
const OUT = path.join(CRATE, 'assets', 'locales');
const CATALOG = path.resolve(CRATE, '../../web/addons/manifests.json');

const args = process.argv.slice(2);
const check = args.includes('--check');

function fail(message) {
    console.error(`gen-locales.mjs: ${message}`);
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
        process.env.RUSTWARP_REFERENCE,
        path.resolve(CRATE, '../../../reference'),
        path.resolve(CRATE, '../../../../reference'),
        '/Users/dia/.t3/projects/rustwarp/reference'
    ];
    for (const candidate of candidates) {
        if (candidate && exists(path.join(candidate, 'scratch-gui', 'src', 'addons'))) {
            return candidate;
        }
    }
    fail('cannot find the TurboWarp reference checkout (set $RUSTWARP_REFERENCE)');
}

const REFERENCE = findReference();
const ADDONS = path.join(REFERENCE, 'scratch-gui', 'src', 'addons');

const catalog = JSON.parse(fs.readFileSync(CATALOG, 'utf8'));
const catalogIds = new Set(catalog.addons.map((addon) => addon.id));

/** Every locale Scratch Addons ships; the filename stem is the locale code. */
function localeCodes(dir) {
    return fs
        .readdirSync(dir)
        .filter((name) => name.endsWith('.json'))
        .map((name) => name.slice(0, -'.json'.length))
        .sort();
}

/** `addons-l10n` + `addons-l10n-settings`, the latter losing to the former. */
function messages(code) {
    const merged = new Map();
    for (const dir of ['addons-l10n-settings', 'addons-l10n']) {
        const file = path.join(ADDONS, dir, `${code}.json`);
        if (!exists(file)) continue;
        for (const [key, value] of Object.entries(JSON.parse(fs.readFileSync(file, 'utf8')))) {
            merged.set(key, value);
        }
    }
    const kept = new Map();
    for (const [key, value] of merged) {
        const at = key.indexOf('/@');
        if (at === -1) continue;
        if (!catalogIds.has(key.slice(0, at))) continue;
        kept.set(key, value);
    }
    return kept;
}

/**
 * The committed files group an addon's keys together, in catalog order (the order
 * of `web/addons/manifests.json`), and sort the keys inside each addon. Keeping
 * that order means a regenerated file diffs only where content changed.
 */
function serializeCatalogOrder(entries) {
    const byAddon = new Map();
    for (const [key, value] of entries) {
        const addon = key.slice(0, key.indexOf('/@'));
        if (!byAddon.has(addon)) byAddon.set(addon, []);
        byAddon.get(addon).push([key, value]);
    }
    const ordered = [];
    for (const id of catalog.addons.map((addon) => addon.id)) {
        const group = byAddon.get(id);
        if (!group) continue;
        group.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
        ordered.push(...group);
    }
    return JSON.stringify(Object.fromEntries(ordered), null, 4);
}

const codes = localeCodes(path.join(ADDONS, 'addons-l10n'));
if (codes.length === 0) fail('no addon l10n bundles found');

// English is not stored here: `rw-addons` takes English addon names, descriptions and setting
// labels from each addon's manifest entry in `web/addons/manifests.json` (see `catalog.rs`),
// and the per-locale tables only hold the non-English overrides.
const exported = codes.filter((code) => code !== 'en');

let stale = 0;
fs.mkdirSync(OUT, {recursive: true});
for (const code of exported) {
    const wanted = serializeCatalogOrder(messages(code));
    const file = path.join(OUT, `${code}.json`);
    const current = exists(file) ? fs.readFileSync(file, 'utf8') : null;
    if (current === wanted) continue;
    stale += 1;
    if (check) {
        console.error(`gen-locales.mjs: ${path.relative(CRATE, file)} is out of date`);
    } else {
        fs.writeFileSync(file, wanted);
        console.log(`wrote ${path.relative(CRATE, file)}`);
    }
}

if (check && stale > 0) {
    fail(`${stale} locale file(s) out of date; run node crates/rw-addons/tools/gen-locales.mjs`);
}
console.log(`${exported.length} locale files ${check ? 'up to date' : 'regenerated'}`);
