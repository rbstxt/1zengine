#!/usr/bin/env python3
# 基準と今回の sb3 について、opcode ごとのブロック数の増減を並べる。

import json
import os
import sys
import zipfile
from collections import Counter


def measure(path):
    counts = Counter()
    with zipfile.ZipFile(path) as z:
        project = json.loads(z.read('project.json'))
    for target in project.get('targets', []):
        for block in target.get('blocks', {}).values():
            if isinstance(block, dict):
                counts[block['opcode']] += 1
    return counts


def measure_dir(path):
    return {
        name: measure(os.path.join(path, name))
        for name in sorted(os.listdir(path))
        if name.endswith('.sb3')
    }


def signed(number):
    if number > 0:
        return '+{}'.format(number)
    return str(number)


def cell(text):
    return str(text).replace('|', '\\|').replace('\n', ' ')


def total(counts):
    return sum(counts.values())


def main():
    if len(sys.argv) != 3:
        print('usage: sb3_opcodes.py BEFORE_DIR AFTER_DIR', file=sys.stderr)
        return 2

    before_files = measure_dir(sys.argv[1])
    after_files = measure_dir(sys.argv[2])
    names = sorted(set(before_files) | set(after_files))

    before_all = Counter()
    after_all = Counter()
    for counts in before_files.values():
        before_all.update(counts)
    for counts in after_files.values():
        after_all.update(counts)

    print('## opcode ごとのブロック数')
    print()
    print('| file | main blocks | PR blocks | 差 |')
    print('| --- | ---: | ---: | ---: |')
    print(
        '| **合計** | {} | {} | {} |'.format(
            total(before_all),
            total(after_all),
            signed(total(after_all) - total(before_all)),
        )
    )
    for name in names:
        before_counts = before_files.get(name)
        after_counts = after_files.get(name)
        before_total = 'main になし' if before_counts is None else total(before_counts)
        after_total = 'PR になし' if after_counts is None else total(after_counts)
        diff = total(after_counts or Counter()) - total(before_counts or Counter())
        print(
            '| {} | {} | {} | {} |'.format(
                cell(name), before_total, after_total, signed(diff)
            )
        )

    for name in names:
        before_counts = before_files.get(name)
        after_counts = after_files.get(name)
        before_total = total(before_counts or Counter())
        after_total = total(after_counts or Counter())
        diff = after_total - before_total
        before_text = 'main になし' if before_counts is None else str(before_total)
        after_text = 'PR になし' if after_counts is None else str(after_total)

        print()
        print('### {}'.format(cell(name)))
        print()
        print('合計: {} → {}（{}）'.format(before_text, after_text, signed(diff)))
        print()

        rows = []
        before_counts = before_counts or Counter()
        after_counts = after_counts or Counter()
        for opcode in set(before_counts) | set(after_counts):
            before_number = before_counts.get(opcode, 0)
            after_number = after_counts.get(opcode, 0)
            number_diff = after_number - before_number
            if number_diff:
                rows.append((opcode, before_number, after_number, number_diff))
        rows.sort(key=lambda row: (-abs(row[3]), row[0]))

        if not rows:
            print('opcode の増減はありません。')
            continue
        print('| opcode | main | PR | 差 |')
        print('| --- | ---: | ---: | ---: |')
        for opcode, before_number, after_number, number_diff in rows:
            print(
                '| {} | {} | {} | {} |'.format(
                    cell(opcode), before_number, after_number, signed(number_diff)
                )
            )
    return 0


sys.exit(main())
