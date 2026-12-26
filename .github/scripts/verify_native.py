"""Exercise the built RowLens binaries in a clean directory on each native OS."""

import argparse
from codecs import BOM_UTF8
from collections import Counter
import csv
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def expect(label, actual, expected):
    if actual != expected:
        raise AssertionError(f"{label}: expected {expected!r}, received {actual!r}")


def verify_exports(folder, title, summary, keys):
    document = (folder / f"{title}.html").read_text(encoding="utf-8")
    marker = '<script id="rowlens-data" type="application/json">'
    expect("report payload count", document.count(marker), 1)
    report = json.loads(document.partition(marker)[2].partition("</script>")[0])
    expect("HTML totals", report["summary"], summary)
    expect("HTML keys", report["keys"], keys)
    expect("HTML truncation", report["truncated"], False)
    counts = {
        "Added": summary["added"], "Removed": summary["removed"],
        "Changed": summary["changed"], "Conflict": summary["conflicts"],
    }
    expect("difference count", report["total"], sum(counts.values()))
    expect("HTML categories", Counter(row["kind"] for row in report["rows"]), Counter(counts))

    columns = report["headers"]
    labels = {"Added": "新增", "Removed": "删除", "Changed": "修改", "Conflict": "待确认"}
    headers = ["类型", "原因", "原表记录号", "新表记录号", "变更列", "额外字段"]
    headers += [f"{name}.{column}" for name in ("原表", "新表") for column in columns]
    path = folder / f"{title}.csv"
    with path.open("rb") as stream:
        expect("CSV encoding marker", stream.read(len(BOM_UTF8)), BOM_UTF8)
    with path.open(encoding="utf-8-sig", newline="") as stream:
        reader = csv.reader(stream, strict=True)
        expect("CSV headings", next(reader), headers)
        # Compare all values and logical record numbers, including quoted line breaks.
        for index, (fields, row) in enumerate(zip(reader, report["rows"], strict=True), 1):
            values = []
            expected = [labels[row["kind"]], row["issue"]]
            for source in (row["left"], row["right"]):
                expected.append(str(source["record"]) if source else "")
                values.extend(source["values"] if source else [""] * len(columns))
            expected.extend([" | ".join(columns[i] for i in row["changed"]), ""])
            expect(f"CSV row {index}", fields, expected + values)
    return report["rows"]


def verify_cli(binary, folder):
    def run(*args):
        return subprocess.check_output(
            [binary, *args, "--temp-dir", "."], cwd=folder, timeout=30, encoding="utf-8"
        )

    output = run("demo", "--csv", "示例.csv", "--html", "示例.html")
    expect("Chinese summary", output.splitlines(), [
        "原表 22 行    新表 24 行    相同 13 行",
        "新增 3    删除 2    修改 6    待确认 3 条源记录",
    ])
    demo = dict(left_rows=22, right_rows=24, added=3, removed=2, changed=6, conflicts=3, unchanged=13)
    rows = verify_exports(folder, "示例", demo, ["订单号", "明细编号"])
    expect("sample order", rows[0]["right"]["values"],
           ["SO-240108", "01", "白瓷手冲壶", "杭州", "3", "158.00", "已发货"])

    # Different encodings of line breaks and reordered columns, without a final newline.
    before = '\ufeff编号,名称,金额\r\n001,"茶,\r\n杯",12.00\r\n1,纸,7\r\n3,纸,5'
    after = '名称\t金额\t编号\n纸\t7\t1\n"茶,\r\n杯"\t12.50\t001\n笔\t8\t4'
    (folder / "原 表.csv").write_bytes(before.encode())
    (folder / "新 表.tsv").write_bytes(after.encode())
    output = run("compare", "原 表.csv", "新 表.tsv", "-k", "编号", "--json",
                 "--csv", "差异.csv", "--html", "差异.html")
    expected = dict(left_rows=3, right_rows=3, added=1, removed=1, changed=1, conflicts=0, unchanged=1)
    expect("fixture summary", json.loads(output), expected)
    rows = verify_exports(folder, "差异", expected, ["编号"])
    change = next(row for row in rows if row["kind"] == "Changed")
    expect("quoted record", change["right"], {"record": 3, "values": ["001", "茶,\r\n杯", "12.50"]})
    expect("updated columns", change["changed"], [2])
    expect("original file", (folder / "原 表.csv").read_bytes(), before.encode())
    expect("updated file", (folder / "新 表.tsv").read_bytes(), after.encode())
    expect("working directory entries", {path.name for path in folder.iterdir()},
           {"原 表.csv", "新 表.tsv", "示例.csv", "示例.html", "差异.csv", "差异.html"})
    print("CLI, UTF-8 CSV and offline HTML verified.", flush=True)


def verify_binaries(binaries, snapshot_dir=None, cli_only=False):
    suffix = ".exe" if os.name == "nt" else ""
    with tempfile.TemporaryDirectory(prefix="rowlens-") as tmp:
        folder = Path(tmp) / "跨平台 验收"
        folder.mkdir()
        verify_cli(binaries / f"rowlens{suffix}", folder)
        if snapshot_dir:
            snapshot_dir.mkdir(parents=True, exist_ok=True)
            for ext in ("csv", "html"):
                shutil.copyfile(folder / f"示例.{ext}", snapshot_dir / f"demo.{ext}")
        if not cli_only:
            desktop = binaries / f"rowlens-desktop{suffix}"
            bundle = binaries / "RowLens.app"
            if bundle.exists():
                subprocess.run(["codesign", "--verify", "--strict", bundle], check=True)
                desktop = bundle / "Contents/MacOS/rowlens-desktop"
            # Supply an explicit stderr handle to the console-less Windows GUI.
            smoke = subprocess.run([desktop, "--smoke-test"],
                                   cwd=folder, stderr=subprocess.PIPE, timeout=90)
            for line in smoke.stderr.splitlines():
                if smoke.returncode or line.startswith(b"Digit advances ("):
                    print(line.decode("utf-8", errors="replace"), flush=True)
            smoke.check_returncode()
            print("Native window smoke test passed.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", choices=("debug", "release"), default="debug")
    parser.add_argument("--cli-only", action="store_true")
    parser.add_argument("--snapshot-dir", type=Path, help="Save only the built-in demo for OS parity checks.")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    binaries = Path(os.environ.get("CARGO_TARGET_DIR") or root / "target").resolve() / args.profile
    verify_binaries(binaries, args.snapshot_dir, args.cli_only)


if __name__ == "__main__":
    main()
