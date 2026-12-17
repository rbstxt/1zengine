#!/usr/bin/env python3
# sb3 の project.json、ブロック数、素材の大きさを並べる。

import json
import os
import sys
import zipfile

print("| file | project.json | blocks | assets | asset bytes | sb3 |")
print("| --- | ---: | ---: | ---: | ---: | ---: |")
for name in sys.argv[1:]:
    with zipfile.ZipFile(name) as z:
        project_bytes = z.read("project.json")
        project = json.loads(project_bytes)
        blocks = sum(
            1
            for target in project.get("targets", [])
            for block in target.get("blocks", {}).values()
            if isinstance(block, dict)
        )
        infos = z.infolist()
        asset_infos = [info for info in infos if info.filename != "project.json"]
        asset_bytes = sum(info.file_size for info in asset_infos)
    print(
        "| {} | {} | {} | {} | {} | {} |".format(
            os.path.basename(name),
            len(project_bytes),
            blocks,
            len(asset_infos),
            asset_bytes,
            os.path.getsize(name),
        )
    )
