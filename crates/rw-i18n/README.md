# rw-i18n

TurboWarp's translations for RustWarp. Message ids are the ones scratch-gui uses with react-intl, so
ported components keep their upstream ids:

```rust
// GUI strings (scratch-gui ids, English default from the JSX)
rw_i18n::t("gui.menuBar.file", "File");                       // "Datei" in de
rw_i18n::t_args("gui.some.count", "{count} items", &[("count", "3")]);

// scratch-blocks labels
rw_i18n::block_msg("MOTION_MOVESTEPS");                        // "gehe %1 er Schritt" in de
rw_i18n::block_msg_or("NOT_A_BLOCK", "unknown label");

// Scratch Addons strings (addons-l10n and addons-l10n-settings ids)
rw_i18n::addon_msg("find-bar/@name");                          // "Editor find bar" / "エディター検索バー"
rw_i18n::addon_msg_args("editor-devtools/orphaned", &[("count", "3")]);
```

## Locale API

```rust
rw_i18n::available_locales();          // &[Locale] in language-menu order (80 locales)
rw_i18n::locale();                     // current Locale
rw_i18n::locale_code();                // "ja", "zh-cn", …
rw_i18n::is_rtl();                     // ar, ckb, fa, he
rw_i18n::set_locale(locale);           // also stores tw:language in localStorage on wasm
rw_i18n::set_locale_code("pt-BR");     // case-insensitive lookup, returns bool
rw_i18n::detect_locale();              // stored choice → navigator.languages → ?locale=/?lang=
```

`Locale::native_name()` is the name shown in TurboWarp's language menu (`日本語`,
`Português Brasileiro`, …). `Locale::from_code` is ASCII-case-insensitive and accepts `_`
separators. The default locale is English.

Detection follows scratch-gui's `src/lib/detect-locale.js`: `localStorage["tw:language"]`, then each browser
language (exact match, then base language), then `?locale=`/`?lang=`. Native builds always detect English.

## Message lookup

- GUI: current locale → embedded English message → the `default` passed by the caller. On English the embedded
  table is skipped so the call site's English string (the react-intl `defaultMessage`) is authoritative.
- Blocks/addons: current locale → English → `""` (or the caller's default with `*_or`). Addon lookups also
  reproduce Scratch Addons' base-language fallback (`pt-br` → `pt`, `es-419` → `es`).
- Missing translations therefore degrade to English, never to a blank label.

ICU formatting covers `{name}`, `{name, number}`, `{name, plural, …}`, `{name, selectordinal, …}`,
`{name, select, …}`, nesting, `offset:`, `=N` cases, `#` inside plural cases, and ICU apostrophe quoting.
Plural categories follow the CLDR cardinal rules for all supported locales, with English/French ordinals.
Numbers are rendered without locale-specific digit grouping; that is enough for the messages currently shipped
(only a few addon strings use plurals) and keeps the formatter dependency-free.

## Data pipeline

`tools/gen.mjs` extracts everything and writes the committed data files plus `src/data.rs`:

| namespace | ids | data |
|---|---|---|
| `gui` | 838 | 1.33 MiB |
| `blocks` | 283 | 0.48 MiB |
| `addons` | 728 | 0.56 MiB |
| **total** | | **2.36 MiB** |

Sources (see the script header for details):

- `@turbowarp/scratch-l10n` — TurboWarp's pruned editor translations, locale names, RTL list;
- `scratch-l10n` — full `editor/{interface,extensions,paint-editor}` translations for ids the pruned bundle drops;
- `scratch-gui/src/lib/tw-translations/generated-translations.json` — TurboWarp-only (`tw.*`) strings;
- `scratch-gui/src/addons/addons-l10n` + `addons-l10n-settings` — addon strings;
- `scratch-gui/src/addons/addons/*/_manifest_entry.js` — English addon names/settings labels;
- `scratch-blocks/msg/scratch_msgs.js` — block labels.

Regenerate (only needed when pulling new translations; requires Node, `npm` and the reference checkout):

```sh
node crates/rw-i18n/tools/gen.mjs
# or point it at a checkout / an already fetched package:
node crates/rw-i18n/tools/gen.mjs --reference /path/to/reference --l10n /path/to/scratch-l10n --upstream /path/to/scratch-l10n-source
```

Missing npm packages are fetched once with `npm pack` into `tools/.cache/` (git-ignored; versions are pinned in
the script and recorded in `data/sources.json`). The generated files are committed, so normal builds never need
npm or the reference checkout.

### Branding pass

RustWarp reuses TurboWarp's translations, so upstream strings name the editor "TurboWarp". Every value is passed
through `applyBranding()` in `tools/gen.mjs` before it is written: the product name becomes **RustWarp**, with
`TurboWarp Packager` as the only exception (a different product, linked to `https://packager.turbowarp.org/`).

TurboWarp host names (`extensions.turbowarp.org`, `docs.turbowarp.org`, `https://turbowarp.org/`) are lowercase and
untouched: they are real links to TurboWarp services the editor still uses. The "not affiliated with TurboWarp"
disclaimers live in Rust (`crates/rw-gui/src/modals/dialogs.rs`), not in generated translation data. `{APP_NAME}`
placeholders expand at lookup time through `rw_i18n::APP_NAME` (also `RustWarp`), so they follow the same rule for
every locale.

A full regeneration also picks up unrelated upstream translation changes. To re-apply only the branding rule to the
committed tables (no reference checkout or npm needed):

```sh
node crates/rw-i18n/tools/gen.mjs --rebrand-only
```

`no_turbowarp_branding_in_visible_messages` in `src/lib.rs` fails CI if any `en`/`ja` message still says
"TurboWarp" (other than `TurboWarp Packager`), so a new upstream snapshot cannot silently reintroduce the old name.

### File format

All integers are little-endian.

```
keys.bin      u32 count, then per key:     u16 byte_len, UTF-8 bytes   (sorted)
<locale>.bin  u32 count, then per entry:   u16 key_index, u16 byte_len, UTF-8 bytes
```

The key list is shared by all locales, so ids are stored once per namespace instead of once per locale. Values
identical to English are omitted for non-English locales and resolved through `en.bin`. Lookup is a binary
search over the sorted key list plus a binary search over the locale's sorted entries.

### Embedding trade-off

The tables are embedded uncompressed with `include_bytes!`. Compression (zstd/flate) would shave the wasm
download by roughly 1.5–2 MiB, but:

- wasm data segments are compressed in transit by the web server anyway;
- a decompressor adds a dependency and code size, and would force every lookup to allocate or cache;
- uncompressed `'static` strings let [`block_msg`] and friends return `&'static str` with no allocation during
  layout.

Instead, only the tables actually used are parsed: `OnceLock`s per namespace/locale mean a Japanese editor
touches the 80-locale key list once plus the `ja` tables, and never allocates the other 79 locales. English
block/addon labels are always parsed because they are the fallback. If wasm size becomes a problem, the format
can be wrapped in a per-locale compressed blob without changing the public API.

## License

The extracted strings and the generator logic come from scratch-gui, scratch-l10n, scratch-blocks and Scratch
Addons (GPL-3.0 / BSD-3-Clause). RustWarp is GPL-3.0-only; upstream copyright notices are retained in the source
files and this README.
