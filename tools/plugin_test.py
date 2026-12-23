#!/usr/bin/env python3
"""Runs every case in the built plugin's tests/ folder with `solidcraft-cli plugin test --require-cases`.

SolidCraft (0.68.0) refuses a package with more than 256 cases. Above that this runs the cases in
parts: each part is a copy of the package with its share of the cases, and at least one case of every
entry, because --require-cases asks for one. Every case runs at least once.

Usage: python3 tools/plugin_test.py dist/solidcraft-mold [path to solidcraft-cli]
"""
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

LIMIT = 256


def parts(cases, limit=LIMIT):
    """`cases` ({file name: entry}) split into the fewest parts that hold at most `limit` each."""
    by_entry = {}
    for name in sorted(cases):
        by_entry.setdefault(cases[name], []).append(name)
    count = 1
    while True:
        out = [set() for _ in range(count)]
        turn = 0
        for names in by_entry.values():
            for name in names:
                out[turn % count].add(name)
                turn += 1
        for part in out:
            for names in by_entry.values():
                if not part.intersection(names):
                    part.add(names[0])
        if all(len(part) <= limit for part in out):
            return out
        count += 1


def main():
    package = Path(sys.argv[1])
    cli = sys.argv[2] if len(sys.argv) > 2 else "solidcraft-cli"
    cases = {}
    for file in (package / "tests").glob("*.json"):
        cases[file.name] = json.loads(file.read_text(encoding="utf-8")).get("entry", "")
    split = parts(cases)
    assert set().union(*split) == set(cases), "a case is in no part"
    failed = False
    for number, part in enumerate(split, 1):
        print(f"part {number} of {len(split)}: {len(part)} of {len(cases)} cases", flush=True)
        with tempfile.TemporaryDirectory() as folder:
            copy = Path(folder) / package.name
            shutil.copytree(package, copy, ignore=lambda _, names: [n for n in names if n in cases and n not in part])
            failed |= subprocess.run([cli, "plugin", "test", str(copy), "--require-cases"]).returncode != 0
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
