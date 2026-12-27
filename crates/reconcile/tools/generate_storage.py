#!/usr/bin/env python3
"""Create four equal-length CSV files for the workspace study in docs/performance.md.

Use id,line as the ordered key or line,id for interleaved input. Each file has
a 14-byte header, then a fixed 100-byte record for each consecutive key.
"""

import argparse
import base64
import hashlib
import random
from pathlib import Path


def generate(path: Path, rows: int, seed: int, repeat: bytes) -> None:
    rng = random.Random(seed)
    digest = hashlib.sha256()
    with path.open("xb") as output:
        header = b"id,line,value\n"
        digest.update(header)
        output.write(header)
        for start in range(0, rows, 1000):
            size = min(1000, rows - start)
            # 60 random bytes encode to 80 Base64 characters, no padding.
            values = repeat * (80 * size) if repeat else base64.b64encode(rng.randbytes(60 * size))
            block = b"".join(
                f"{i // 100:015d},{i % 100:02d},".encode("ascii") +
                values[j * 80:(j + 1) * 80] + b"\n"
                for j, i in enumerate(range(start, start + size))
            )
            digest.update(block)
            output.write(block)
        length = output.tell()
    print(path.name, length, digest.hexdigest())


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="empty or new output directory")
    parser.add_argument("--rows", type=int, default=10_000, help="rows per file (default 10000)")
    args = parser.parse_args()
    if not 1 <= args.rows <= 10**17:
        parser.error("row count must fit the 17-digit key and be positive")
    args.directory.mkdir(parents=True, exist_ok=True)
    if any(args.directory.iterdir()):
        parser.error("choose an empty or new output directory")
    for seed, (name, repeat) in enumerate((
        ("steady-a", b"x"), ("steady-b", b"y"), ("noise-a", b""), ("noise-b", b""),
    ), start=200):
        generate(args.directory / (name + ".csv"), args.rows, seed, repeat)


if __name__ == "__main__":
    main()
