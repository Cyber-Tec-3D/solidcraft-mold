#!/usr/bin/env python3
"""Checks kept molds that Bolts & Base worked on.

  solidcraft-cli plugin test dist/solidcraft-mold --out DIR
  python3 tools/bolts_base_check.py [--cli solidcraft-cli] [--bolt 4.5] DIR/bolts-base-*.sc

For each design: the halves, bases and silicone overlap nowhere, closed or as the bases and then the
halves come off; and every bolt hole in one piece carries on in line in the piece it bolts to.
Exits 1 if a check fails.
"""
import argparse, os, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from round_mold_check import SMALL, overlap, run


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--cli", default="solidcraft-cli")
    a.add_argument("--bolt", type=float, default=4.5, help="the bolt holes' diameter")
    a.add_argument("--halves", default="Mold top,Mold bottom", help="the two halves' names, a comma between")
    a.add_argument("designs", nargs="+")
    o = a.parse_args()
    bad = 0
    for design in o.designs:
        found = run(o.cli, design, [{"command": "inspect.measure", "params": {}}])[0]["bodies"]
        box = {b["name"]: b["bbox"] for b in found}
        halves = [n for n in o.halves.split(",") if n in box]
        bases = [n for n in box if n.startswith("Mold base plate")]
        if len(halves) != 2:
            sys.exit(f"{design}: no two halves: {list(box)}")
        mid = {n: [(p + q) / 2 for p, q in zip(box[n]["min"], box[n]["max"])] for n in box}
        # The halves part along the axis their middles differ most on.
        gap = [mid[halves[0]][i] - mid[halves[1]][i] for i in range(3)]
        axis = max(range(3), key=lambda i: abs(gap[i]))
        moves = [(n, "XYZ".index(n[-1]), 1 if n[-2] == "+" else -1) for n in bases]
        moves += [(halves[0], axis, 1 if gap[axis] > 0 else -1), (halves[1], axis, -1 if gap[axis] > 0 else 1)]
        pieces = halves + bases + [n for n in box if n == "Silicone"]
        cmds, what = [{"command": "inspect.interference", "params": {"bodies": pieces}}], ["closed"]
        for name, i, way in moves:
            done = 0
            for far in (0.5, 4, 80):
                cmds.append({"command": "solid.move", "params": {"bodies": [name], "translate": [way * (far - done) if k == i else 0 for k in range(3)]}})
                what.append(None)
                cmds.append({"command": "inspect.interference", "params": {"bodies": [p for p in pieces if p != "Silicone"]}})
                what.append(f"{name} {far} mm off")
                done = far
        n = len(cmds)
        shown = halves + bases
        cmds = [{"command": "model.faces", "params": {"body": p}} for p in shown] + cmds
        replies = run(o.cli, design, cmds)
        lines = {}
        for name, reply in zip(shown, replies):
            for f in reply["faces"]:
                c = f.get("cylinder")
                if not c or abs(2 * c["radius"] - o.bolt) > 1e-3:
                    continue
                i = max(range(3), key=lambda k: abs(c["axis"][k]))
                lines.setdefault((i, *(round(c["origin"][k], 2) + 0.0 for k in range(3) if k != i)), set()).add(name)
        alone = [k for k, v in lines.items() if len(v) < 2]
        worst = [(overlap(r), w) for r, w in zip(replies[-n:], what) if w]
        failed = [(round(v, 2), w) for v, w in worst if v > SMALL] + [f"a hole in {lines[k]} at {k} meets no other" for k in alone]
        bad += len(failed)
        print(f"{'FAIL' if failed else 'ok  '}  {os.path.basename(design)}: {len(lines)} bolt lines, {len(worst)} places, worst overlap {max(worst)[0]:.3f} mm3", *failed)
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
