#!/usr/bin/env python3
"""Make the generated npm installer unpack on every Windows setup.

cargo-dist unpacks with Windows PowerShell's Expand-Archive. Started from PowerShell 7,
under the default script policy, or with a space in the path, that unpacks nothing and
still reports success (axodotdev/cargo-dist#2437, #2530). Windows ships tar.exe, which
reads zip files and has none of those problems.
"""

from __future__ import annotations

import sys
from pathlib import Path

UNPACK_START = '                  result = spawnSync("powershell.exe", ['
UNPACK_END = "                  ]);\n"
UNPACK = """                  result = spawnSync(
                    join(process.env.SystemRoot, "System32", "tar.exe"),
                    ["-xf", tempFile, "-C", this.installDirectory],
                  );
"""
COMMENT = """                  // Windows does not have "unzip" by default on many installations, instead
                  // we use Expand-Archive from powershell
"""
NEW_COMMENT = """                  // Windows ships tar.exe, which also reads zip files. The full path avoids
                  // another tar, such as the one in Git for Windows.
"""
INSTALLED = """      .then(() => {
        if (!suppressLogs) {
"""
CHECKED = """      .then(() => {
        if (!this.exists()) {
          throw new Error("the archive was unpacked without the program in it");
        }
        if (!suppressLogs) {
"""


def patch(source: str) -> str:
    for expected in (UNPACK_START, COMMENT, INSTALLED):
        if source.count(expected) != 1:
            raise SystemExit("patch-npm-installer: cargo-dist changed its npm installer; review this patch")
    before, rest = source.split(UNPACK_START)
    _, after = rest.split(UNPACK_END, 1)
    return (before + UNPACK + after).replace(COMMENT, NEW_COMMENT).replace(INSTALLED, CHECKED)


if __name__ == "__main__":
    installer = Path(sys.argv[1]) / "binary-install.js"
    installer.write_text(patch(installer.read_text(encoding="utf-8")), encoding="utf-8")
