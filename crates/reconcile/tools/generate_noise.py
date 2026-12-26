#!/usr/bin/env python3
"""Generate two hard-to-compress CSV files without buffering a full table."""

import argparse
import base64
import json
import math
import random
from pathlib import Path


def generate(directory: Path, rows: int, sparse: bool) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    before, after, counts = (
        directory / name for name in ("before.csv", "after.csv", "expected.json")
    )
    for path in (before, after, counts):
        if path.exists():
            raise FileExistsError(f"Refusing to overwrite {path}")

    left = random.Random(71)
    right = random.Random(93)
    step = 104729
    while math.gcd(step, rows) != 1:
        step += 1

    changes = 0
    with before.open("xb") as a, after.open("xb") as b:
        a.write(b"id,payload\n")
        b.write(b"id,payload\n")
        for i in range(rows):
            key = i * step % rows
            prefix = b"%06d," % key
            old = base64.b64encode(left.randbytes(210))
            if not sparse:
                new = base64.b64encode(right.randbytes(210))
            elif key % 10_000 == 0:
                new = (b"y" if old.startswith(b"x") else b"x") + old[1:]
            else:
                new = old
            changes += int(new != old)
            a.write(prefix + old + b"\n")
            b.write(prefix + new + b"\n")

    summary = dict(
        left_rows=rows, right_rows=rows, added=0, removed=0,
        changed=changes, conflicts=0, unchanged=rows - changes,
    )
    data = json.dumps(summary, indent=2)
    with counts.open("x", encoding="utf-8") as output:
        output.write(data + "\n")
    print(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--rows", type=int, default=550_000, help="records per input")
    parser.add_argument("--sparse", action="store_true", help="change only every 10,000th key")
    args = parser.parse_args()
    if args.rows < 1:
        parser.error("rows must be positive")
    generate(**vars(args))
