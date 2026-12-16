# Costume editor

`Editor::show` edits the current costume on the active target. An asset pane that tracks its own selection can call `Editor::show_for_costume` with the selected zero-based index. Pass runtime events to `Editor::on_event`.

## Runtime contract

- `Command::GetCostumeAsset { target, index }` requests source data for a costume. The matching `Event::CostumeAsset { target, index, asset_id, data_url }` carries a base64 data URL. The editor checks the target, index, and asset ID against the current selection before loading it.
- `Raw("renameCostume")` takes `[index, name, targetId]`.
- `Raw("updateSvg")` takes `[index, svg, rotationCenterX, rotationCenterY, targetId]`. The center is relative to the exported SVG origin in SVG units.
- `Raw("updateBitmap")` takes `[index, pngDataUrl, rotationCenterX, rotationCenterY, 2, targetId]`. The PNG is cropped to nontransparent pixels and the center is measured in bitmap pixels. The host serializes writes per costume.

The canvas uses the scratch-paint document coordinates. A stage unit is two canvas units. Vector items retain their SVG structure and are rendered with resvg. The bitmap canvas stores 960×720 RGBA pixels. The checked-in tool icons come from TurboWarp scratch-paint under GPL-3.0-only. Scratch font files were unpacked from the WOFF2 files in TurboWarp scratch-gui and retain their notices. See [font license](assets/fonts/OFL.txt).
