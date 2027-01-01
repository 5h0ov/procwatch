"""Writes THIRD-PARTY-LICENSES.txt: the notices of everything built into procwatch.exe and pw.exe.

    python installer/licenses.py target/release/THIRD-PARTY-LICENSES.txt

The release workflow puts it in the installer and the zip. It's made from the libraries actually used,
so it can't go out of date, and fails when one comes without a licence text that can be passed on.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"
RULE = "\n\n" + "=" * 80 + "\n\n"


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout.decode("utf-8")


def read(path):
    return path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()


def texts(folder):
    """The licence files of a library, and of the fonts one of them carries."""
    named = re.compile(r"licen[cs]e|copying|notice|copyright", re.I)
    files = (f for f in sorted(folder.rglob("*")) if f.is_file() and f.suffix not in (".rs", ".ttf"))
    return [f for f in files if named.search(f.name) or (f.parent.name == "fonts" and f.suffix == ".txt")]


# What ends up in the exes: not build tools, tests or macros, which only run while building.
used = set()
tree = ["tree", "--locked", "--target", TARGET, "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}"]
for line in cargo(*tree, "-p", "procwatch", "-p", "procwatch-cli").splitlines():
    if line.strip():
        name, version = line.split()[:2]
        used.add((name, version.lstrip("v")))

packages = json.loads(cargo("metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET))["packages"]
# Ours have no source.
libraries = sorted((p for p in packages if p["source"] and (p["name"], p["version"]) in used), key=lambda p: p["name"])

apache, others, missing = [], [], []
for p in libraries:
    licence = p["license"] or ""
    head = f"{p['name']} {p['version']}\n{p['repository'] or 'https://crates.io/crates/' + p['name']}"
    files = texts(Path(p["manifest_path"]).parent)
    # Where there's a choice, Apache-2.0 is taken: one text covers them all, with any NOTICE file.
    if "Apache-2.0" in licence and " AND " not in licence:
        apache.append(head.replace("\n", "  "))
        files = [f for f in files if "notice" in f.name.lower()]
    elif not files:
        missing.append(f"{p['name']} {p['version']} ({licence or 'no licence given'})")
    if files:
        others.append("\n\n".join([f"{head}\nLicence: {licence}", *map(read, files)]))
if missing:
    sys.exit("No licence text to pass on for: " + ", ".join(missing))
if not libraries:
    sys.exit("No libraries found")

parts = [
    "procwatch is made with the work of others. These are their licences.\n"
    "procwatch's own are in LICENSE-MIT and LICENSE-APACHE.",
    "Lucide icons\nhttps://lucide.dev\n\n" + read(ROOT / "crates/app/assets/LUCIDE-LICENSE"),
    *others,
    "Used under the Apache License 2.0, which follows:\n\n"
    + "\n".join(["Rust standard library  https://github.com/rust-lang/rust", *apache]),
    read(ROOT / "LICENSE-APACHE"),
]
out = Path(sys.argv[1])
out.write_text(RULE.join(parts) + "\n", encoding="utf-8", newline="\r\n")
print(f"{out}: {len(libraries)} libraries, {out.stat().st_size // 1024} KB")
