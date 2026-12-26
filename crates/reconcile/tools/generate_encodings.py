#!/usr/bin/env python3
"""Generate paired UTF-8 and mixed-encoding orders without holding a table in memory."""

import argparse
import csv
import json
import shutil
from pathlib import Path

from generate import permutation, positive


def generate(folder: Path, thousands: int, shuffled: bool):
    folder.mkdir(parents=True, exist_ok=True)
    if any(folder.iterdir()):
        raise FileExistsError(f"Choose an empty directory: {folder}")
    rows = thousands * 1000
    codecs = ("gb18030", "big5") if shuffled else ("utf-16le", "utf-16be")
    fields = ["訂單號", "明細", "門市", "品名", "城市", "出貨日期", "金額", "付款", "備註"]
    for side, codec in zip(("left", "right"), codecs):
        right = side == "right"
        plain = folder / f"{side}.csv"
        order = permutation(rows, 1730 if right else 1729) if shuffled else range(rows)
        with plain.open("x", encoding="utf-8", newline="") as stream:
            emit = csv.writer(stream).writerow
            emit(fields[::-1] if right else fields)
            for i in order:
                case = i % 1000
                key = rows + i if shuffled and right and case == 0 else i
                changed = right and 1 <= case <= (15 if shuffled else 1)
                row = [
                    f"{key // 4:012d}", f"{key % 4:02d}", f"中區-{i % 137:03d}",
                    ("白瓷手沖壺", "磨豆機", "玻璃咖啡杯")[i % 3],
                    ("台北", "新竹", "台中", "香港")[i % 4],
                    f"2026-02-{i % 28 + 1:02d}", f"{19 + i % 2300 + int(changed)}.50",
                    "信用卡付款" if i % 5 else "現金付款",
                    '倉庫,"甲區"\r\n當日配送' if i % 37 == 0 else "訂單已完成",
                ]
                if shuffled and case == 17:
                    row[0] = ""
                if right:
                    row.reverse()
                    if shuffled and case == 18:
                        row.append("額外資料")
                emit(row)
                if shuffled and not right and case == 16:
                    emit(row)
        mixed = folder / f"{side}.{codec}.csv"
        with plain.open(encoding="utf-8", newline="") as source, \
                mixed.open("x", encoding=codec, newline="") as output:
            if codec.startswith("utf-16"):
                output.write("\ufeff")
            shutil.copyfileobj(source, output, length=65536)

    # Per 1,000 in shuffled mode, one replaced key, 15 changes, and three
    # conflict cases affecting 3 (duplicate), 2 (empty), and 2 (extra) records.
    extras = thousands if shuffled else 0
    expected = dict(left_rows=rows + extras, right_rows=rows, added=extras, removed=extras,
                    changed=thousands * (15 if shuffled else 1), conflicts=7 * extras,
                    unchanged=thousands * (981 if shuffled else 999))
    with (folder / "expected.json").open("x", encoding="utf-8") as out:
        print(json.dumps(expected, indent=2), file=out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="new or empty directory")
    parser.add_argument("--thousands", type=positive, default=1, help="base rows per side in thousands")
    parser.add_argument("--shuffle", action="store_true", help="shuffle both sides and include conflicts")
    args = parser.parse_args()
    generate(args.directory, args.thousands, args.shuffle)
