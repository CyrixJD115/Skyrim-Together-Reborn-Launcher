#!/usr/bin/env python3
"""Build and package STR Launcher locally or on GitHub Actions."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import zipfile
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def git(*args):
    return subprocess.check_output(["git", *args])


def revision(version, tag=None):
    """Identify the commit and distinguish edits made between local builds."""
    if git("rev-parse", "--is-shallow-repository").strip() != b"false":
        raise ValueError("Commit counts need full history. Run git fetch --unshallow first.")
    head = git("rev-parse", "HEAD").decode().strip()
    count = int(git("rev-list", "--count", head))
    rev = f"c{count}-{head[:7]}"
    if tag is not None:
        if tag != f"v{version}":
            raise ValueError(f"Tag {tag} must match Cargo.toml version v{version}.")
        if git("rev-parse", f"refs/tags/{tag}^{{commit}}").decode().strip() != head:
            raise ValueError(f"Tag {tag} points at a different commit.")

    diff = git("diff", "--binary", "--no-color", "--no-ext-diff", "--no-textconv", head, "--")
    new_files = git("ls-files", "--others", "--exclude-standard", "-z")
    if diff or new_files:
        if tag is not None:
            raise ValueError("Release builds require a clean Git checkout.")
        digest = hashlib.sha256(diff)
        for name in new_files.split(b"\0")[:-1]:
            path = os.fsdecode(name)
            digest.update(name + b"\0")
            if os.path.islink(path):
                digest.update(os.fsencode(os.readlink(path)))
            elif os.path.isfile(path):
                digest.update(git("hash-object", "--no-filters", "--", path))
        rev += f"-d{digest.hexdigest()[:6]}"
    return rev


def compile_launcher(rev, target):
    # Cargo reports the actual output path even with a custom target directory.
    cmd = ["cargo", "build", "--release", "--locked", "--bin", "str-launcher",
           "--message-format=json-render-diagnostics"]
    if target:
        cmd.extend(["--target", target])
    messages = subprocess.check_output(cmd, env={**os.environ, "STR_BUILD_REVISION": rev})
    for line in messages.splitlines():
        msg = json.loads(line)
        if (msg["reason"] == "compiler-artifact" and msg["target"]["name"] == "str-launcher"
                and msg["executable"]):
            return Path(msg["executable"])
    raise ValueError("Cargo did not report a launcher executable.")


def package(binary, stage, build):
    windows = binary.suffix.lower() == ".exe"
    platform = "Windows" if windows else "Linux"
    name = f"STR-Launcher-v{build}-{platform}"
    asset = stage / (name + (".exe" if windows else ".AppImage"))
    archive = stage / (name + ".zip")
    files = [asset, archive]
    if windows:
        shutil.copy2(binary, asset)
    else:
        native = stage / name
        shutil.copy2(binary, native)
        files.append(native)
        today = datetime.now(timezone.utc).date().isoformat()
        subprocess.run(["bash", "scripts/package-appimage.sh", native, asset, build, today],
                       check=True)

    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as out:
        out.write(asset, asset.name)
    return name, files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", help="Cargo target, e.g. x86_64-pc-windows-gnu")
    parser.add_argument("--out-dir", type=Path, default=Path("dist"))
    parser.add_argument("--tag", help="Require a clean checkout at this release tag")
    args = parser.parse_args()
    destination = args.out_dir.resolve()
    os.chdir(ROOT)
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"]
    ))
    version = next(p["version"] for p in meta["packages"] if p["name"] == "str-launcher")
    rev = revision(version, args.tag)
    build = f"{version}-{rev}"
    print(f"Building STR Launcher v{build}", flush=True)
    binary = compile_launcher(rev, args.target)
    with tempfile.TemporaryDirectory(dir=meta["target_directory"]) as temp:
        name, files = package(binary, Path(temp), build)
        if revision(version, args.tag) != rev:
            raise ValueError("Source changed during the build. Run the build again.")
        destination.mkdir(parents=True, exist_ok=True)
        for file in files:
            shutil.move(file, destination / file.name)
            print(destination / file.name)
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
            print(f"version={version}", f"name={name}", f"asset={files[0].name}",
                  f"archive={files[1].name}", sep="\n", file=out)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"Build failed: {error}")
