#!/usr/bin/env python3
"""Create a reproducible UTF-8 reconciliation workload with bounded memory.

Example: python3 tools/generate.py /tmp/reconcile-million --rows 1000000 --shuffle
Use order_id,line_no as the composite key. Never overwrites existing files.
"""

import argparse
import csv
import json
import math
import random
from pathlib import Path


def positive(value: str) -> int:
    number = int(value)
    if number < 1:
        raise argparse.ArgumentTypeError("must be positive")
    return number


def permutation(size: int, seed: int):
    """An affine permutation of the row indices without storing a list."""
    if size == 1:
        yield 0
        return
    rng = random.Random(seed)
    step = rng.randrange(1, size)
    while math.gcd(step, size) != 1:
        step = rng.randrange(1, size)
    start = rng.randrange(size)
    for i in range(size):
        yield (start + step * i) % size


def generate(directory, rows, width, shuffle, conflicts, seed, padding, reorder):
    directory.mkdir(parents=True, exist_ok=True)
    left, right, expected = (directory / s for s in ("left.csv", "right.csv", "expected.json"))
    for path in (left, right, expected):
        if path.exists():
            raise FileExistsError(f"Refusing to overwrite {path}")
    headers = ["order_id", "line_no", "quantity", *[f"value_{i}" for i in range(3, width)]]
    # Include text, leading zeroes, UTF-8, escaped quotes and embedded newlines.
    templates = [
        [f"{i:03d}-{j:02d}-{'样本' if j == 3 else 'demo'}" for j in range(3, width)]
        for i in range(32)
    ]
    if width > 3:
        templates[0][0] = '华东,"一级"\n仓库'
    extra = "X" * padding

    def write(path, is_right):
        order = permutation(rows, seed) if shuffle and is_right else range(rows)
        reverse = reorder and is_right
        with path.open("x", newline="", encoding="utf-8-sig", buffering=1024 * 1024) as file:
            emit = csv.writer(file).writerow
            emit(headers[::-1] if reverse else headers)
            for i in order:
                case = i % 100
                row_id = rows + i if is_right and case == 0 else i
                item = [
                    f"{row_id // 4:012d}",
                    f"{row_id % 4:02d}",
                    (i % 71) + int(case == 1 and is_right),
                    *templates[i % len(templates)],
                ]
                if extra:
                    item[-1] = str(item[-1]) + extra
                if conflicts and case == 3:
                    item[0] = ""
                if reverse:
                    item.reverse()
                if conflicts and case == 4 and is_right:
                    item.append("extra field")
                emit(item)
                if conflicts and case == 2 and is_right:
                    emit(item)

    write(left, False)
    write(right, True)

    def cases(index):
        return (rows + 99 - index) // 100

    duplicates, blank, bad = [cases(i) if conflicts else 0 for i in (2, 3, 4)]
    summary = {
        "left_rows": rows,
        "right_rows": rows + duplicates,
        "added": cases(0),
        "removed": cases(0),
        "changed": cases(1),
        "conflicts": duplicates * 3 + blank * 2 + bad * 2,
        "unchanged": rows - cases(0) - cases(1) - duplicates - blank - bad,
    }
    data = json.dumps(summary, indent=2)
    with expected.open("x", encoding="utf-8") as output:
        output.write(data + "\n")
    print(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="new or empty output directory")
    parser.add_argument("--rows", type=positive, default=1_000_000, help="base rows per side")
    parser.add_argument("--width", type=positive, default=8, help="columns including two key columns")
    parser.add_argument("--shuffle", action="store_true", help="permute the right file")
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--reorder", action="store_true", help="reverse the right columns")
    parser.add_argument("--conflicts", action="store_true", help="duplicate, blank and wrong width")
    parser.add_argument("--padding", type=int, default=0, help="additional bytes per record")
    args = parser.parse_args()
    if not 3 <= args.width <= 16384 or not 0 <= args.padding <= 4_000_000:
        parser.error("width must be in 3..16384 and padding in 0..4000000")
    generate(**vars(args))
