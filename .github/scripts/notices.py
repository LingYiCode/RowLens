"""Collect third-party Rust notices from the locked, locally cached crates."""

import json
from pathlib import Path
import re
import subprocess
from urllib.parse import urlsplit


# Include bundled notices (e.g. FreeType's FTL.TXT), but not src/copying.rs.
NOTICE = re.compile(
    r"(?:unlicen[cs]e|licen[cs]es?|copying|notices?|copyright|ftl)"
    r"(?:[-_ ][\w.-]+|\.(?:txt|md|rst|lib|mit|apache))?",
    re.I,
)
EMAIL = re.compile(r"[\w.+%'-]+@[\w.-]+\.[a-zA-Z]{2,}")


def _crates(target):
    def cargo(command, *args):
        return subprocess.check_output(
            ["cargo", "+stable", command, "--locked", "--offline", *args],
            encoding="utf-8",
        )

    tree = cargo("tree", "-e", "normal", "-p", "rowlens", "--prefix", "none",
                 "--format", "{p}", "--target", target)
    # Drop path, source, duplicate and proc-macro annotations from Cargo's display.
    selected = set(re.findall(r"^([\w-]+) v(\S+)", tree, re.MULTILINE))
    data = json.loads(cargo("metadata", "--format-version=1", "--filter-platform", target))
    packages = [p for p in data["packages"] if (p["name"], p["version"]) in selected]
    if not selected or selected != {(p["name"], p["version"]) for p in packages}:
        raise RuntimeError("Could not match Cargo's dependency tree to the locked metadata")
    return sorted((p for p in packages if p["id"] not in data["workspace_members"]),
                  key=lambda p: (p["name"], p["version"]))


def _texts(crate):
    root = Path(crate["manifest_path"]).resolve().parent
    files = {f for f in root.rglob("*") if NOTICE.fullmatch(f.name)
             and not {"tests", "examples", "benches"}.intersection(f.relative_to(root).parts)}
    if crate["license_file"]:
        files.add(root / crate["license_file"])
    for file in sorted(files):
        if not file.is_file() or file.is_symlink() or not file.resolve().is_relative_to(root):
            continue
        body = file.read_text(encoding="utf-8-sig", errors="replace").strip()
        if body and "\0" not in body:
            yield file.name, EMAIL.sub("[email omitted]", body)


def write_notices(path: Path, *, target: str | None = None) -> None:
    """Write notices for the native target, or an explicit cross-build target."""
    if target is None:
        info = subprocess.check_output(["rustc", "+stable", "-vV"], encoding="utf-8")
        target = next(line.split()[1] for line in info.splitlines() if line.startswith("host:"))
    packages = _crates(target)
    lines = [
        "RowLens | Third-party Rust dependencies",
        f"Platform: {target} | {len(packages)} packages",
        "Normal Cargo dependencies, excluding workspace members.",
        "Identical texts share a reference. Contact email addresses are omitted.",
        "Original files are available in the linked source packages.",
    ]
    texts = {}
    for package in packages:
        name, version = package["name"], package["version"]
        spdx = re.sub(r"\s*/\s*", " OR ", package["license"] or "NOASSERTION")
        lines.extend(["", f"{name} {version}", f"  SPDX: {spdx}"])
        repo = urlsplit(package["repository"] or "")
        if repo.scheme in ("https", "http") and repo.hostname and not repo.username:
            lines.append(f"  Repository: {repo.scheme}://{repo.hostname}{repo.path}")
        if package["source"] == "registry+https://github.com/rust-lang/crates.io-index":
            lines.append(f"  Source: https://crates.io/crates/{name}/{version}")
        files = list(_texts(package))
        if not files:
            lines.append("  No local license text bundled. Consult the source listed above.")
        for filename, text in files:
            number = texts.setdefault(text, len(texts) + 1)
            lines.append(f"  {filename} [{number}]")

    lines.extend(["", "License and notice texts"])
    for body, number in texts.items():
        lines.extend(["", f"[{number}]", body])
    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
