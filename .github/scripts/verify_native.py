"""Exercise the built RowLens binaries in a clean directory on each native OS."""

import argparse
from codecs import BOM_UTF8
from collections import Counter
import csv
import hashlib
import json
import mmap
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time


# Resolve fixtures from the checkout even when testing an extracted package.
ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests/fixtures"

# v0.3.0 demo bytes. Only intentional sample or data-format changes should
# update these. The surrounding HTML template can evolve independently.
DEMO_CSV = "f8a825fe6e8904f3612824b4be36997c86f1ad96d5f4904c407a46d8a2e3d540"
DEMO_PAYLOAD = "f6ffcd678de2839a5138b3f935b83522bac76f4467de9ca8dea3135d1c134955"


def expect(label, actual, expected):
    if actual != expected:
        raise AssertionError(f"{label}: expected {expected!r}, received {actual!r}")


def report_payload(path):
    document = path.read_bytes()
    marker = b'<script id="rowlens-data" type="application/json">'
    expect("report payload count", document.count(marker), 1)
    return document.partition(marker)[2].partition(b"</script>")[0]


def verify_exports(folder, title, summary, keys, column_scope=None):
    report = json.loads(report_payload(folder / f"{title}.html"))
    expect("HTML totals", report["summary"], summary)
    expect("HTML category filter", report["scope"], None)
    if column_scope is None:
        expect("default scope omitted", "column_scope" in report, False)
    else:
        expect("HTML column scope", report["column_scope"], column_scope)
        expect("HTML retained names", report["headers"], [p["left"] for p in column_scope["pairs"]])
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
    right = [p["right"] for p in column_scope["pairs"]] if column_scope else columns
    headers += [f"原表.{name}" for name in columns] + [f"新表.{name}" for name in right]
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


SCOPE_OPTIONS = (
    "-k", "订单号", "-k", "行号",
    "--map", "订单号", "单号", "--map", "行号", "明细", "--map", "金额", "实付",
    "--ignore-left", "更新时间", "--ignore-left", "历史标签", "--ignore-right", "批次",
)


def verify_column_scope(folder, run):
    expected = json.loads((FIXTURES / "column_scope_expected.json").read_bytes())
    scope = expected["column_scope"]
    inputs = ("column_scope_before.csv", "column_scope_after.csv")
    for name in inputs:
        shutil.copyfile(FIXTURES / name, folder / name)
    output = run("compare", *inputs, *SCOPE_OPTIONS, "--json", "--csv", "scope.csv", "--html", "scope.html")
    expect("scoped JSON", json.loads(output), dict(expected["summary"], column_scope=scope))
    (folder / "scope.json").write_bytes(output)
    rows = verify_exports(folder, "scope", expected["summary"], scope["keys"], scope)
    for row, (kind, left_id, right_id) in zip(rows, expected["records"], strict=True):
        expect("category", row["kind"], kind)
        expect("left source record", (row["left"] or {}).get("record"), left_id)
        expect("right source record", (row["right"] or {}).get("record"), right_id)
    for side, name in zip(("left", "right"), inputs, strict=True):
        expect("source unchanged", (folder / name).read_bytes(), (FIXTURES / name).read_bytes())
        with (FIXTURES / name).open(encoding="utf-8", newline="") as stream:
            source = list(csv.reader(stream, strict=True))
        positions = [source[0].index(pair[side]) for pair in scope["pairs"]]
        for row in rows:
            if item := row[side]:
                original = source[item["record"] - 1]
                expect("retained values", item["values"], [original[i] for i in positions])
    expect("projected change", rows[0]["changed"], [2])
    expect("duplicate group", all("重复键" in row["issue"] for row in rows[2:5]), True)
    expect("missing ignored tail", rows[5]["issue"], "字段数异常，预期 6 列，实际 5 列")
    expect("invalid peer", "另一侧同键记录异常" in rows[6]["issue"], True)

    # Keep scope visible when there are no differences or data rows to export.
    same = run("compare", "原 表.csv", "原 表.csv", "-k", "编号", "--json", "--fail-on-diff",
               "--ignore-left", "金额", "--ignore-right", "金额",
               "--csv", "empty.csv", "--html", "empty.html")
    same_scope = dict(pairs=[dict(left=n, right=n) for n in ("编号", "名称")],
                      ignored_left=["金额"], ignored_right=["金额"], keys=["编号"])
    summary = dict(left_rows=3, right_rows=3, added=0, removed=0, changed=0, conflicts=0, unchanged=3)
    expect("empty JSON", json.loads(same), dict(summary, column_scope=same_scope))
    verify_exports(folder, "empty", summary, same_scope["keys"], same_scope)


def verify_encodings(binary, folder):
    # Decode the same two orders from independent standard-library encoders.
    # Keep these inputs and exports out of the shared snapshot set.
    before = '單號,項,名稱\r\n001,01,"台灣\r\n甲"\r\n001,02,🌲\r\n'
    after = '項|名稱|單號\r\n02|乙|001\r\n01|"台灣\r\n甲"|001\r\n'
    expected = dict(left_rows=2, right_rows=2, added=0, removed=0, changed=1, conflicts=0, unchanged=1)
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        root = Path(tmp)
        baseline = None
        for left, right in [("utf-8", "utf-8"), ("gb18030", "big5"), ("utf-16le", "utf-16be")]:
            for name, text, encoding in (("a", before, left), ("b", after, right)):
                marker = "\ufeff" if encoding.startswith("utf-16") else ""
                (root / name).write_bytes((marker + text).encode(encoding))
            command = [binary, "compare", "a", "b", "-k", "單號", "-k", "項", "--json",
                       "--temp-dir", ".", "--csv", "diff.csv", "--html", "diff.html",
                       "--left-encoding", left, "--right-encoding", right]
            output = subprocess.check_output(command, cwd=root, timeout=30)
            expect("mixed input totals", json.loads(output), expected)
            exports = (output, (root / "diff.csv").read_bytes(), (root / "diff.html").read_bytes())
            if baseline is None:
                baseline = exports
            expect("identical exports after decoding", exports == baseline, True)
            for name in ("diff.csv", "diff.html"):
                (root / name).unlink()
        # The final UTF-16BE record is complete. A trailing half-unit starts record 4.
        byte = (root / "b").stat().st_size + 1
        with (root / "b").open("ab") as file:
            file.write(b"\0")
        bad = subprocess.run(command, cwd=root, capture_output=True, timeout=30)
        expect("invalid encoding exit", bad.returncode, 2)
        expect("no partial summary", bad.stdout, b"")
        for hint in ("新表", "UTF-16BE", "第 4 条记录", f"第 {byte} 字节"):
            expect("invalid source location", hint in bad.stderr.decode("utf-8"), True)
        expect("invalid encoding cleanup", {p.name for p in root.iterdir()}, {"a", "b"})


def verify_rules(binary, folder):
    # Reuse the independently checked UTF-8 exports, but reload the same
    # synthetic data from a pair of files with different encodings.
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        root = Path(tmp)
        left = (folder / "column_scope_before.csv").read_bytes().decode("utf-8")
        right = (folder / "column_scope_after.csv").read_bytes().decode("utf-8")
        (root / "a").write_bytes(left.encode("gb18030"))
        (root / "b").write_bytes(("\ufeff" + right).encode("utf-16be"))
        name = "月结.rowlens.json"

        def run(*args, code=0):
            result = subprocess.run([binary, *args], cwd=root, capture_output=True, timeout=30)
            expect("rules command exit", result.returncode, code)
            if "--progress" in args and code == 0:
                log = result.stderr.decode("utf-8")
                for marker in ("读取原表", "读取新表", "对齐记录", "写入 CSV", "写入 HTML", "对账完成  临时峰值"):
                    expect("progress on stderr", marker in log, True)
                for private in (name, "scope.csv", "scope.html", "订单号", str(root)):
                    expect("private values excluded from progress", private in log, False)
            return result.stdout

        save = ("rules", "save", "a", "b", *SCOPE_OPTIONS, "--left-encoding", "gbk",
                "--right-encoding", "utf-16be", "--out", name)
        run(*save)
        rules = (root / name).read_bytes()
        scope = json.loads((folder / "scope.json").read_bytes())["column_scope"]
        expect("portable rule settings", json.loads(rules), dict(
            version=1, keys=scope["keys"], ignored_left=scope["ignored_left"],
            ignored_right=scope["ignored_right"],
            mappings=[p for p in scope["pairs"] if p["left"] != p["right"]],
            left=dict(encoding="gb18030", delimiter="auto", headers=next(csv.reader(left.splitlines()))),
            right=dict(encoding="utf-16be", delimiter="auto", headers=next(csv.reader(right.splitlines()))),
        ))
        run(*save, code=2)
        expect("rule overwrite protection", (root / name).read_bytes(), rules)
        check = ("rules", "check", "a", "b", "--rules", name)
        expect("header-only preflight", "未检查数据记录" in run(*check).decode(), True)
        compare = ("compare", "a", "b", "--rules", name, "--json", "--temp-dir", ".",
                   "--csv", "scope.csv", "--html", "scope.html")
        run(*compare, "--left-delimiter", "auto", code=2)
        expect("saved rule JSON", run(*compare, "--progress"), (folder / "scope.json").read_bytes())
        for export in ("scope.csv", "scope.html"):
            path = root / export
            expect("saved rule export", path.read_bytes() == (folder / export).read_bytes(), True)
            path.unlink()
        (root / "a").write_bytes(left.replace("更新时间", "更新日期", 1).encode("gb18030"))
        run(*check, code=2)
        expect("drift prevents comparison", run(*compare, code=2), b"")
        expect("no partial exports", {p.name for p in root.iterdir()}, {"a", "b", name})


def verify_interrupts(binary, folder):
    # Set dispositions in a child, never in the CI runner. exec keeps the same
    # PID so the signal only targets this test's CLI after its workspace exists.
    launch = """import os, signal, sys
signal.signal(int(sys.argv[1]), signal.SIG_IGN if sys.argv[2] == 'ignore' else signal.SIG_DFL)
os.execv(sys.argv[3], sys.argv[3:])
"""
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        root = Path(tmp)
        scratch = root / "scratch"
        scratch.mkdir()
        source = root / "a.csv"
        with source.open("w", encoding="utf-8") as f:
            f.write("id,v\n")
            for i in range(250_000):
                f.write(f"{i:06},x\n")
        size = source.stat().st_size
        for sig, disposition in [(signal.SIGINT, "default"), (signal.SIGTERM, "default"),
                                 (signal.SIGHUP, "default"), (signal.SIGHUP, "ignore")]:
            args = [sys.executable, "-c", launch, str(int(sig)), disposition, binary,
                    "compare", "a.csv", "a.csv", "-k", "id", "--memory-mib", "1",
                    "--temp-dir", "scratch", "--csv", "out.csv", "--json", "--progress"]
            with subprocess.Popen(args, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as job:
                try:
                    deadline = time.monotonic() + 20
                    while not any(scratch.iterdir()):
                        if job.poll() is not None or time.monotonic() >= deadline:
                            raise AssertionError(f"{sig.name}: CLI did not create a workspace")
                        time.sleep(0.002)
                    job.send_signal(sig)
                    job.send_signal(sig)
                    out, err = job.communicate(timeout=30)
                finally:
                    if job.poll() is None:
                        job.kill()
            expect("scratch cleanup", list(scratch.iterdir()), [])
            expect("source unchanged", source.stat().st_size, size)
            expect("completion only on success", "对账完成" in err.decode("utf-8"), disposition == "ignore")
            if disposition == "ignore":
                expect("inherited ignored hangup", job.returncode, 0)
                expect("completed rows", json.loads(out)["unchanged"], 250_000)
                (root / "out.csv").unlink()
            else:
                expect(f"{sig.name} exit", job.returncode, 128 + sig)
                expect("no partial summary", out, b"")
            expect("no partial exports", {p.name for p in root.iterdir()}, {"a.csv", "scratch"})


def unavailable_temp(folder):
    # Change only the child process. A file cannot serve as a temporary directory.
    blocked = folder / "示例.csv"
    return {**os.environ, "TMP": str(folder / "missing"), "TEMP": str(blocked)}


def verify_invoker(binary):
    # Both distributed binaries carry GPUI's UTF-8 Windows manifest.
    # Read the declaration without loading or requesting elevation.
    with binary.open("rb") as source, mmap.mmap(source.fileno(), 0, access=mmap.ACCESS_READ) as image:
        entries = re.findall(rb"<requestedExecutionLevel\b[^>]{1,256}>", image)
    if len(entries) != 1 or not (
        re.search(rb"""\blevel\s*=\s*["']asInvoker["']""", entries[0])
        and re.search(rb"""\buiAccess\s*=\s*["']false["']""", entries[0])
    ):
        raise RuntimeError(f"{binary.name} must request asInvoker with uiAccess=false")
    print(f"{binary.name}: asInvoker, uiAccess=false")


def verify_windows_workspace(binary, folder, expected):
    env = unavailable_temp(folder)
    for temporary in (env, {**env, "TMP": env["TEMP"]}):
        output = subprocess.check_output(
            [binary, "demo", "--json"], cwd=folder, env=temporary, timeout=30
        )
        expect("sample and comparison with invalid Windows temp", json.loads(output), expected)
    bad = subprocess.run(
        [binary, "demo", "--temp-dir", "missing", "--json"],
        cwd=folder, env=env, capture_output=True, timeout=30,
    )
    if bad.returncode == 0 or (folder / "missing").exists():
        raise RuntimeError("Explicit workspace was created or silently replaced")
    print("Invalid Windows TMP/TEMP recovered. Explicit workspace honored.")


def verify_cli(binary, folder):
    def run(*args):
        return subprocess.check_output(
            [binary, *args, "--temp-dir", "."], cwd=folder, timeout=30
        )

    output = run("demo", "--csv", "示例.csv", "--html", "示例.html")
    expect("Chinese summary", output.decode("utf-8").splitlines(), [
        "原表 22 行    新表 24 行    相同 13 行",
        "新增 3    删除 2    修改 6    待确认 3 条源记录",
    ])
    demo = dict(left_rows=22, right_rows=24, added=3, removed=2, changed=6, conflicts=3, unchanged=13)
    if os.name == "nt":
        verify_windows_workspace(binary, folder, demo)
    expect("default JSON bytes", run("demo", "--json"),
           json.dumps(demo, separators=(",", ":")).encode() + b"\n")
    expect("default CSV bytes", hashlib.sha256((folder / "示例.csv").read_bytes()).hexdigest(), DEMO_CSV)
    expect("default payload bytes", hashlib.sha256(report_payload(folder / "示例.html")).hexdigest(),
           DEMO_PAYLOAD)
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
    verify_column_scope(folder, run)
    verify_rules(binary, folder)
    verify_encodings(binary, folder)
    if os.name == "posix" and binary.suffix != ".exe":
        verify_interrupts(binary, folder)
    expect("working directory entries", {path.name for path in folder.iterdir()},
           {"原 表.csv", "新 表.tsv", "示例.csv", "示例.html", "差异.csv", "差异.html",
            "column_scope_before.csv", "column_scope_after.csv", "scope.json", "scope.csv", "scope.html",
            "empty.csv", "empty.html"})
    print("CLI, saved rules, input encodings, column scope, UTF-8 CSV and offline HTML verified.", flush=True)


def verify_binaries(binaries, snapshot_dir=None, cli_only=False):
    suffix = ".exe" if os.name == "nt" else ""
    if os.name == "nt" and not cli_only:
        verify_invoker(binaries / "rowlens-desktop.exe")
        verify_invoker(binaries / "rowlens.exe")
    with tempfile.TemporaryDirectory(prefix="rowlens-") as tmp:
        folder = Path(tmp) / "跨平台 验收"
        folder.mkdir()
        verify_cli(binaries / f"rowlens{suffix}", folder)
        if snapshot_dir:
            snapshot_dir.mkdir(parents=True, exist_ok=True)
            for ext in ("csv", "html"):
                shutil.copyfile(folder / f"示例.{ext}", snapshot_dir / f"demo.{ext}")
            for ext in ("json", "csv", "html"):
                shutil.copyfile(folder / f"scope.{ext}", snapshot_dir / f"scope.{ext}")
        if not cli_only:
            desktop = binaries / f"rowlens-desktop{suffix}"
            bundle = binaries / "RowLens.app"
            if bundle.exists():
                subprocess.run(["codesign", "--verify", "--strict", bundle], check=True)
                desktop = bundle / "Contents/MacOS/rowlens-desktop"
            # Supply an explicit stderr handle to the console-less Windows GUI.
            smoke = subprocess.run([desktop, "--smoke-test"],
                                   env=unavailable_temp(folder) if os.name == "nt" else None,
                                   cwd=folder, stderr=subprocess.PIPE, timeout=90)
            for line in smoke.stderr.splitlines():
                if smoke.returncode or line.startswith((b"Digit advances (", b"Interactive guide: ")):
                    print(line.decode("utf-8", errors="replace"), flush=True)
            smoke.check_returncode()
            if b"Interactive guide: 6 visible targets, price comparison and replay verified" not in smoke.stderr:
                raise RuntimeError("Native six-step guide did not report completion")
            print("Native window smoke test passed.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", choices=("debug", "release"), default="debug")
    parser.add_argument("--cli-only", action="store_true")
    parser.add_argument("--snapshot-dir", type=Path, help="Save synthetic exports for OS parity checks.")
    args = parser.parse_args()
    binaries = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target").resolve() / args.profile
    verify_binaries(binaries, args.snapshot_dir, args.cli_only)


if __name__ == "__main__":
    main()
