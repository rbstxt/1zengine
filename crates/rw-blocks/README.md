# Vertical block editor

`Editor::show` lays out the category rail, flyout and code workspace. The editor owns each target's block XML model, edits and undo history. Pass eframe's target format to `Editor::new` to enable the wgpu paint callback. `Editor::default` uses egui meshes, which also lets tests exercise the editor without a GPU.

Each script has a cached tessellated outline and a GPU buffer. Scrolling and zooming update the view transform and culling. Install `rw_theme::Theme` in the egui context before showing the editor. The workspace uses its text renderer for block labels, flyout labels and category names. Color selection reads the theme's GUI mode, accent and block palette. `RenderOptions` can override the block palette for addons.

## Runtime

Pass every `rw_core::Event` to `Editor::on_event`. The editor consumes workspace XML, toolbox updates, extension category definitions, monitor state, script and block glows, and reporter values. Toolbox updates contain VM extension categories and block JSON. The editor fills in the core categories from the generated stage and sprite templates, using the editing target's costume, backdrop and sound defaults.

Edits emit `Command::BlockEvent`. A create event carries an XML string for the root block and its descendants. A move uses Blockly's comma-separated coordinate format, which the web bridge converts to a VM coordinate object. Editing operations send a common event group. Monitor events have `listener: "flyout"` and go to both VM flyout listeners. The variable, list, broadcast, procedure and comment dialogs belong to the editor. They use egui modals and send the resulting events through the same runtime.

## Addon hooks

- `set_hooks` installs a `Hooks` implementation. `Hooks::context_menu` receives the clicked block, if any, and appends labeled entries with an addon-defined ID. The caller drains chosen entries through `take_addon_actions`.
- `Hooks::overlay` receives the clipped workspace painter and `WorkspaceView`, which maps world positions to screen positions.
- `render_options` and `set_render_options` expose the grid, flyout, zoom controls, zoom limits and color palette.
- `block_count` returns the count of non-shadow blocks on the editing target. `set_highlight` marks a block or a script for glow rendering.

## Generated data

Run `node crates/rw-blocks/tools/generate.mjs` from the repository root. The script uses the read-only default reference directory from `AGENTS.md`. Pass a different parent directory as the first argument to regenerate against another checkout.

The generator evaluates Scratch Blocks' vertical definitions and scratch-gui's overrides without a DOM. It captures English block messages, theme colors, SVG media and the stage, sprite and initial toolbox XML. The checked-in output is used directly by Rust and requires no Node.js at build time. Scratch Blocks definitions and renderer geometry retain upstream copyright attribution. TurboWarp scratch-gui source and assets are GPL-3.0.
