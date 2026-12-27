#!/usr/bin/env python3
"""Takes kept round molds apart and measures what they run into.

  scripts/test.sh keeps no designs; run the cases with
    solidcraft-cli plugin test dist/solidcraft-mold --out DIR
  then
    python3 tools/round_mold_check.py [--cli solidcraft-cli] DIR/round-mold-*.sc

For each design: the mold's pieces and the part overlap nowhere; each jacket sector pulls straight out
from the axis, and the plate pieces lift away from the open face, without cutting into the part.
The part is the one body that is not a "Round mold ..." piece. Exits 1 if a check fails.
"""
import argparse, json, math, os, subprocess, sys, tempfile

SMALL = 0.5  # mm3: touching faces, not an overlap


def run(cli, design, commands):
    with tempfile.TemporaryDirectory() as d:
        script, out = os.path.join(d, "s.json"), os.path.join(d, "o.json")
        with open(script, "w") as f:
            json.dump({"commands": commands}, f)
        p = subprocess.run([cli, "run", script, "--in", design, "--results", "--quiet", "--json-out", out], capture_output=True, text=True)
        if p.returncode:
            sys.exit(f"{design}: {p.stderr.strip()}")
        with open(out, encoding="utf-8") as f:
            return json.load(f)


def overlap(reply):
    return sum(p.get("volume_mm3") or 0.0 for p in reply["interferences"])


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--cli", default="solidcraft-cli")
    a.add_argument("designs", nargs="+")
    o = a.parse_args()
    bad = 0
    for design in o.designs:
        bodies = run(o.cli, design, [{"command": "inspect.measure", "params": {}}])[0]["bodies"]
        jacket = [b for b in bodies if b["name"].startswith("Round mold jacket")]
        plate = [b for b in bodies if b["name"].startswith("Round mold plate")]
        part = [b for b in bodies if not b["name"].startswith("Round mold")]
        if len(part) != 1 or not jacket or not plate:
            sys.exit(f"{design}: not a round mold and its part: {[b['name'] for b in bodies]}")
        part = part[0]["name"]
        ends = lambda bs: [(min(b["bbox"]["min"][i] for b in bs), max(b["bbox"]["max"][i] for b in bs)) for i in range(3)]
        j, p = ends(jacket), ends(plate)
        # The plate reaches past the jacket at one end of the axis and nowhere else.
        gaps = [(abs(q - r), i, 1 if e else -1) for i in range(3) for e, (q, r) in enumerate(zip(j[i], p[i]))]
        _, axis, way = max(g for g in gaps if (p[g[1]][1] > j[g[1]][1] + 0.1) == (g[2] > 0) and g[0] > 0.1)
        mid = [(lo + hi) / 2 for lo, hi in j]
        names = [b["name"] for b in jacket + plate] + [part]
        cmds, what = [{"command": "inspect.interference", "params": {"bodies": names}}], ["closed"]

        def pull(names, d, label, steps=(0.5, 5, 40)):
            done = 0
            for far in steps:
                cmds.append({"command": "solid.move", "params": {"bodies": names, "translate": [x * (far - done) for x in d]}})
                what.append(None)
                cmds.append({"command": "inspect.interference", "params": {"bodies": names + [part]}})
                what.append(f"{label} out {far} mm")
                done = far

        for b in jacket:
            d = [c - m for c, m in zip(b["center_of_mass"], mid)]
            d[axis] = 0
            n = math.hypot(*d)
            pull([b["name"]], [x / n for x in d], b["name"])
        pull([b["name"] for b in plate], [way if i == axis else 0 for i in range(3)], "the plate", (0.2, 0.5, 5, 40))
        worst = [(overlap(r), w) for r, w in zip(run(o.cli, design, cmds), what) if w]
        failed = [(round(v, 2), w) for v, w in worst if v > SMALL]
        bad += len(failed)
        print(f"{'FAIL' if failed else 'ok  '}  {os.path.basename(design)}: {len(jacket)} + {len(plate)} pieces, {len(worst)} places, worst overlap {max(worst)[0]:.3f} mm3", *failed)
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
