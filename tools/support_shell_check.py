#!/usr/bin/env python3
"""Geometry checks for the support shell cases beyond the plugin test expectations.

Runs the support-shell cases in tests/ through `solidcraft-cli plugin test --out DIR` for a
staged package (or uses an existing --out DIR) and checks on the saved designs:
  1. The picked silicone (and inserts) keep their volume and bounding box; only shell bodies
     are added, and every shell piece is closed and has exactly one shell (no loose plugs).
  2. `inspect.interference {}` finds no overlap involving a shell body (a pre-existing
     silicone/insert peg overlap is allowed), with no unchecked or truncated pairs.
  3. `inspect.clearance` shows no overlap and at least 0.3 mm gap between each shell piece and
     the silicone (and inserts), and the shell floor is on the base plane.
  4. Closed-top cases keep the pour side open: test points above the middle are outside the
     shell, and split halves do not overlap each other.

Usage: python tools/support_shell_check.py [--out DIR] [--skip-run]
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = ROOT / "tests"

# case stem -> design fixture, shell bodies, input bodies, base axis/sign, open-top point checks
CASES = {
    "support-shell-block-open": ("support-shell-block-open.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-block-open-ribs": ("support-shell-block-open.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-block-open-silhouette": ("support-shell-block-open.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-block-open-pour-x": ("support-shell-block-open.sc", ["Support shell"], ["Silicone"], (0, -1), []),
    "support-shell-block-insert": ("support-shell-block-insert.sc", ["Support shell"], ["Silicone", "Support insert 1"], (2, -1), []),
    "support-shell-block-closed-silhouette": ("support-shell-block-closed.sc", ["Support shell"], ["Silicone"], (2, -1), [[15, 10, z] for z in (11, 12, 13, 14, 16, 18)]),
    "support-shell-block-closed-split-z": ("support-shell-block-closed.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), [[15, 10, z] for z in (0, 5, 10, 12, 14, 16)]),
    "support-shell-pawn-auto": ("support-shell-pawn.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-pawn-silhouette": ("support-shell-pawn.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-pawn-split-z": ("support-shell-pawn.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-sweep-loft": ("support-shell-sweep-loft.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-raw-sweep": ("support-shell-raw-sweep.sc", ["Support shell A", "Support shell B"], ["Silicone"], (2, -1), []),
    "support-shell-cup-silhouette": ("support-shell-cup.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-tube-silhouette": ("support-shell-tube.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-block-outline": ("support-shell-block-outline.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-thin-fin": ("support-shell-thin-fin.sc", ["Support shell"], ["Silicone"], (2, -1), []),
    "support-shell-ball-silhouette": ("support-shell-ball.sc", ["Support shell"], ["Silicone"], (2, -1), []),
}
ALLOWED_PREEXISTING = {("Silicone", "Support insert 1")}


def cli(args, **kw):
    return subprocess.run(["solidcraft-cli", *args], capture_output=True, text=True, encoding="utf-8", **kw)


def measure(design: Path, tmp: Path):
    out = tmp / "measure.json"
    r = cli(["eval", str(design), "--json-out", str(out), "--quiet"])
    if r.returncode != 0 or not out.exists():
        raise RuntimeError(f"measure failed for {design}: {r.stderr[-300:]}")
    return json.loads(out.read_text(encoding="utf-8"))


def run_checks(design: Path, commands, tmp: Path, tag: str):
    script = tmp / f"{tag}.json"
    out = tmp / f"{tag}-out.json"
    script.write_text(json.dumps(commands), encoding="utf-8")
    r = cli(["run", str(script), "--in", str(design), "--results", "--json-out", str(out), "--quiet"])
    if not out.exists():
        raise RuntimeError(f"check script failed for {design}: {r.stderr[-300:]}")
    return json.loads(out.read_text(encoding="utf-8"))


def run_suite(out_dir: Path):
    stage = Path(tempfile.mkdtemp(prefix="support-shell-pkg-")) / "solidcraft-mold"
    shutil.copytree(ROOT / "dist" / "solidcraft-mold", stage)
    if (stage / "tests").exists():
        shutil.rmtree(stage / "tests")
    (stage / "tests").mkdir()
    for stem in CASES:
        shutil.copy(TESTS / f"{stem}.json", stage / "tests" / f"{stem}.json")
    for f in TESTS.glob("support-shell-*.sc"):
        shutil.copy(f, stage / "tests" / f.name)
    out_dir.mkdir(parents=True, exist_ok=True)
    r = cli(["plugin", "test", str(stage), "--out", str(out_dir)])
    ok = r.returncode == 0 or all(f"FAIL  {stem}" not in r.stdout for stem in CASES)
    print(r.stdout.splitlines()[-1] if r.stdout else r.stderr[-200:])
    if not ok:
        print(r.stdout)
        raise SystemExit("plugin test failed for a support-shell case")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=None)
    ap.add_argument("--skip-run", action="store_true")
    args = ap.parse_args()
    out_dir = Path(args.out) if args.out else Path(tempfile.mkdtemp(prefix="support-shell-out-"))
    if not args.skip_run:
        run_suite(out_dir)
    tmp = Path(tempfile.mkdtemp(prefix="support-shell-check-"))
    failures = []
    for stem, (fixture, shells, inputs, (base_axis, base_sign), points) in CASES.items():
        design = out_dir / f"{stem}.sc"
        if not design.exists():
            failures.append(f"{stem}: no saved design")
            continue
        source = measure(TESTS / fixture, tmp)
        result = measure(design, tmp)
        src_b = {b["name"]: b for b in source["bodies"]}
        res_b = {b["name"]: b for b in result["bodies"]}
        for name in inputs:
            if name not in res_b:
                failures.append(f"{stem}: input `{name}` missing after the run")
                continue
            a, b = src_b[name], res_b[name]
            if abs(a["volume_mm3"] - b["volume_mm3"]) > 1e-6 or a["bbox"] != b["bbox"]:
                failures.append(f"{stem}: input `{name}` changed")
        for name in shells:
            if name not in res_b or res_b[name].get("closed") is not True or res_b[name]["volume_mm3"] <= 0:
                failures.append(f"{stem}: shell `{name}` missing, open or empty")
            elif res_b[name].get("kernel", {}).get("shells") != 1:
                failures.append(f"{stem}: shell `{name}` has {res_b[name].get('kernel', {}).get('shells')} closed shells, not one solid")
        config = [[b, name] for name in shells for b in inputs]
        commands = [
            {"command": "inspect.interference", "params": {}},
            {"command": "inspect.clearance", "params": {"pairs": config, "clearance": 2.0}},
        ]
        if len(shells) == 2:
            commands.append({"command": "inspect.clearance", "params": {"pairs": [[shells[0], shells[1]]], "clearance": 0.05}})
        if points:
            commands.append({"command": "inspect.classify_points", "params": {"body": shells[-1], "points": points}})
        replies = run_checks(design, commands, tmp, stem)
        inter = replies[0]
        if inter.get("unchecked") or inter.get("truncated") or inter.get("budget_exceeded"):
            failures.append(f"{stem}: interference check incomplete")
        for hit in inter.get("interferences", []):
            pair = tuple(sorted((hit["a"], hit["b"])))
            if any(hit["a"] == s or hit["b"] == s for s in shells) or pair not in ALLOWED_PREEXISTING:
                failures.append(f"{stem}: interference {hit['a']} <-> {hit['b']} ({hit.get('volume_mm3')} mm3)")
        clear = replies[1]
        if clear.get("overlaps") or clear.get("unchecked_count") or clear.get("truncated"):
            failures.append(f"{stem}: clearance overlaps or incomplete: {clear.get('overlaps')} {clear.get('unchecked')}")
        for pair in clear.get("near", []):
            if pair["distance_mm"] < 0.3 - 1e-6:
                failures.append(f"{stem}: {pair['a']} <-> {pair['b']} gap {pair['distance_mm']:.4f} < 0.3 mm")
        # Floor on the base plane: the lowest shell coordinate along the base axis is the input's
        # lowest coordinate less clearance (0.3) and base thickness (3).
        if len(shells) == 1:
            lo_in = min(res_b[n]["bbox"]["min"][base_axis] for n in inputs)
            lo_sh = res_b[shells[0]]["bbox"]["min"][base_axis] if base_sign < 0 else res_b[shells[0]]["bbox"]["max"][base_axis]
            expected = lo_in + base_sign * (0.3 + 3.0)
            if abs(lo_sh - expected) > 1e-3:
                failures.append(f"{stem}: base plane {lo_sh} != {expected}")
        if len(shells) == 2:
            halves = replies[2]
            if halves.get("overlaps") or halves.get("unchecked_count"):
                failures.append(f"{stem}: split halves overlap: {halves.get('overlaps')}")
            if points:
                classes = replies[3]["results"]
                if any(r["class"] != "outside" for r in classes):
                    failures.append(f"{stem}: pour side covered: {[r['class'] for r in classes]}")
        elif points:
            classes = replies[2]["results"]
            if any(r["class"] != "outside" for r in classes):
                failures.append(f"{stem}: pour side covered: {[r['class'] for r in classes]}")
        print(f"checked {stem}")
    shutil.rmtree(tmp, ignore_errors=True)
    if failures:
        print("\nFAILURES:")
        for f in failures:
            print(" -", f)
        sys.exit(1)
    print(f"support shell checks passed ({len(CASES)} cases)")


if __name__ == "__main__":
    main()
