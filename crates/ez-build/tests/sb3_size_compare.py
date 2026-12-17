#!/usr/bin/env python3
# 基準と今回の sb3 について、project.json とブロック数を比べる。

import json
import os
import sys
import zipfile


def measure(path):
    with zipfile.ZipFile(path) as z:
        project_bytes = z.read("project.json")
        project = json.loads(project_bytes)
        blocks = sum(
            1
            for target in project.get("targets", [])
            for block in target.get("blocks", {}).values()
            if isinstance(block, dict)
        )
    return len(project_bytes), blocks


def main():
    before_dir, after_dir = sys.argv[1], sys.argv[2]
    print('| file | 前 project.json | 後 project.json | 前 blocks | 後 blocks |')
    print('| --- | ---: | ---: | ---: | ---: |')
    for name in sorted(os.listdir(after_dir)):
        if not name.endswith('.sb3'):
            continue
        before = measure(os.path.join(before_dir, name))
        after = measure(os.path.join(after_dir, name))
        print('| {} | {} | {} | {} | {} |'.format(name, before[0], after[0], before[1], after[1]))


main()
