"""Package native binaries and the docs. Never include the build tree or user data."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile

from notices import write_notices
from verify_native import verify_binaries


def assemble(out, binaries, platform, version):
    ext = ".exe" if platform == "windows-x64" else ""
    shutil.copy2(binaries / ("rowlens" + ext), out)
    shutil.copy2("docs/quickstart.md", out / "README.md")
    write_notices(out / "THIRD-PARTY-NOTICES.txt")
    for doc in ("LICENSE", "NOTICE", "assets/desktop/LICENSE-Lucide"):
        shutil.copy2(doc, out)
    if platform != "macos-arm64":
        shutil.copy2(binaries / ("rowlens-desktop" + ext), out)
        return

    app = out / "RowLens.app"
    executable = app / "Contents/MacOS/rowlens-desktop"
    executable.parent.mkdir(parents=True)
    shutil.copy2(binaries / "rowlens-desktop", executable)
    resources = app / "Contents/Resources"
    resources.mkdir()
    shutil.copy2("assets/desktop/rowlens.icns", resources)
    metadata = {
        "CFBundleExecutable": executable.name,
        "CFBundleIconFile": "rowlens.icns",
        "CFBundleIdentifier": "app.rowlens.desktop",
        "CFBundleName": "RowLens",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "NSHighResolutionCapable": True,
    }
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps(metadata))
    subprocess.run(["codesign", "--force", "--sign", "-", "--timestamp=none", app], check=True)
    subprocess.run(["codesign", "--verify", "--strict", app], check=True)


def anonymize_owner(member):
    member.uid = member.gid = 0
    member.uname = member.gname = ""
    return member


def checksum(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    # Keep LF on Windows so sha256sum yields an exact match on Linux.
    path.with_name(path.name + ".sha256").write_bytes(f"{digest.hexdigest()}  {path.name}\n".encode())
    print(path, flush=True)


def installer(payload, version, dest):
    path = dest / f"RowLens-v{version}-setup-x64.exe"
    subprocess.run([
        "pwsh", "-NoProfile", "-NonInteractive", "-File", "installer/windows/build.ps1",
        "-Payload", payload.resolve(), "-Version", version, "-Output", path.resolve(),
    ], check=True)
    if not path.is_file() or path.is_symlink() or path.stat().st_size == 0:
        raise RuntimeError("Missing Windows setup executable")
    checksum(path)


def package(platform, version, binaries, dest):
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:[-+][\w.+-]+)?", version):
        raise ValueError("Unexpected package version")
    tag = f"v{version}"
    if os.getenv("GITHUB_EVENT_NAME") == "push" and tag != os.getenv("GITHUB_REF_NAME"):
        raise ValueError(f"The pushed tag must match Cargo.toml ({tag})")
    base = f"RowLens-{tag}-{platform}"
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / base
        out.mkdir()
        assemble(out, binaries, platform, version)
        if platform == "windows-x64":
            path = dest / (base + ".zip")
            with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
                for src in sorted(out.iterdir()):
                    archive.write(src, f"{base}/{src.name}")
            # Build the installer from the exact same allowlisted payload.
            installer(out, version, dest)
        else:
            path = dest / (base + ".tar.gz")
            with tarfile.open(path, "w:gz", compresslevel=6) as archive:
                archive.add(out, arcname=base, filter=anonymize_owner)
    checksum(path)
    return path, base


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--snapshot-dir", type=Path, help="Verify the unpacked application and save demo exports.")
    args = parser.parse_args()
    targets = {("Windows", "X64"): "windows-x64", ("Linux", "X64"): "linux-x64",
               ("macOS", "ARM64"): "macos-arm64"}
    os_arch = os.environ["RUNNER_OS"], os.environ["RUNNER_ARCH"]
    data = json.loads(subprocess.check_output([
        "cargo", "+stable", "metadata", "--locked", "--offline", "--format-version=1", "--no-deps"
    ]))
    version = next(p["version"] for p in data["packages"] if p["name"] == "rowlens")
    archive, base = package(targets[os_arch], version,
                            Path(data["target_directory"]) / "release", Path("dist/packages"))
    if args.snapshot_dir:
        # Reopen only the archive built above. Exercise exactly what users receive.
        with tempfile.TemporaryDirectory(prefix="rowlens-package-") as tmp:
            shutil.unpack_archive(archive, tmp)
            verify_binaries(Path(tmp) / base, args.snapshot_dir)
