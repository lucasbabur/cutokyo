#!/usr/bin/env python3
"""Build the cutokyo CLI and stage it as the desktop package's Tauri sidecar.

`tauri.cli.conf.json` lists `binaries/cutokyo` as an externalBin, which Tauri
resolves to `binaries/cutokyo-<target triple>[.exe]`. Run this before any
`tauri build --config crates/cutokyo-desktop/tauri.cli.conf.json`.
"""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[2]


def host_triple() -> str:
    for line in subprocess.check_output(["rustc", "-vV"], text=True).splitlines():
        if line.startswith("host: "):
            return line.removeprefix("host: ")
    raise SystemExit("stage-cli-sidecar: rustc did not report a host triple")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", help="Rust target triple; defaults to the host, as tauri build does")
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    command = ["cargo", "build", "--release", "--locked", "-p", "cutokyo-cli"]
    if args.target:
        command += ["--target", args.target]
    if args.offline:
        command.append("--offline")
    subprocess.run(command, cwd=ROOT, check=True)
    triple = args.target or host_triple()
    suffix = ".exe" if "windows" in triple else ""
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    built = target_dir / (args.target or "") / "release" / f"cutokyo{suffix}"
    staged = ROOT / "crates/cutokyo-desktop/binaries" / f"cutokyo-{triple}{suffix}"
    staged.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(built, staged)
    print(staged)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
