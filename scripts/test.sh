#!/bin/sh
# Runs every case in tests/ on the real host, in batches.
#
# `solidcraft-cli plugin test` takes at most 256 cases from a package's tests/ folder. This
# copies the built package once per batch, each copy with every design file and its share of
# the cases, and tests each copy with --require-cases. The cases are dealt out entry by entry,
# so each batch has a case for every entry (an entry with one case gets it in every batch);
# every case runs at least once.
#
# Usage: scripts/test.sh [solidcraft-cli] [batch size]   (after scripts/build.sh)
set -eu
cli=${1:-solidcraft-cli}
size=${2:-200}
id=$(python3 -c 'import json; print(json.load(open("plugin.json"))["id"])')
pkg="dist/$id"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

python3 - "$pkg" "$work" "$size" <<'EOF'
import glob, json, math, os, shutil, sys
pkg, work, size = sys.argv[1], sys.argv[2], int(sys.argv[3])
cases = sorted(glob.glob(os.path.join(pkg, "tests", "*.json")))
n = max(1, math.ceil(len(cases) / size))
by_entry = {}
for c in cases:
    with open(c) as f:
        by_entry.setdefault(json.load(f).get("entry"), []).append(c)
batches = [[] for _ in range(n)]
for entry in sorted(by_entry, key=str):
    group = by_entry[entry]
    if len(group) < n:
        for b in batches:
            b.append(group[0])
        group = group[1:]
    for i, c in enumerate(group):
        batches[i % n].append(c)
for i, b in enumerate(batches):
    dest = os.path.join(work, str(i), os.path.basename(pkg))
    shutil.copytree(pkg, dest)
    for old in glob.glob(os.path.join(dest, "tests", "*.json")):
        os.remove(old)
    for c in sorted(set(b)):
        shutil.copy(c, os.path.join(dest, "tests"))
    print(f"batch {i + 1} of {n}: {len(set(b))} cases")
EOF

status=0
for dir in "$work"/*/; do
    "$cli" plugin test "$dir$id" --require-cases || status=1
done
exit $status
