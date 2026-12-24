#!/usr/bin/env python3
"""Does the base of Mold Base (trial) follow its parameters? Changes them in a design the tool made,
with solidcraft-cli and without the plugin, and compares with a calculation by hand: every body's
volume and box, one piece each, and in the B plate a hole of the right diameter at every pin and screw.

  1. one parameter after the other, then ten at once: all must match, with no failed feature;
  2. sizes that make no sense, changed one by one (a feature must fail) and in one command (it must
     be refused). A wrong body with no message is an error here.

Make the design first, then run this on it:
    solidcraft-cli plugin test dist/solidcraft-mold --out target/out
    python3 tools/mold_base_check.py target/out/mold-base-trial-default-sizes.sc [--markdown]
"""
import json
import math
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

ONE_BY_ONE = {
    "mold_width": 210, "mold_length": 280, "plate_a": 65, "plate_x1": 30, "plate_b": 75, "support_plate": 40,
    "riser": 90, "riser_width": 40, "clamp_top": 30, "clamp_bottom": 32, "insert_width": 100, "insert_length": 120,
    "insert_a": 30, "insert_b": 35, "insert_clear": 0.2, "guide_pin_dia": 20, "guide_pin_x": 80, "guide_pin_y": 100,
    "screw_dia": 10, "screw_head_dia": 20, "screw_head_height": 14, "screw_depth": 28, "screw_x1": 80, "screw_y": 40,
    "hole_clear": 0.25,
}
TOGETHER = {"mold_width": 260, "mold_length": 300, "plate_a": 70, "plate_b": 80, "insert_width": 120,
            "insert_length": 150, "guide_pin_x": 105, "guide_pin_y": 125, "screw_x1": 110, "screw_y": 80}
SENSELESS = [
    ("insert wider than the plates", {"insert_width": 250}),
    ("pocket as wide as the plates", {"insert_width": 199.9}),
    ("insert deeper than plate B", {"insert_b": 80}),
    ("insert deeper than plate A", {"insert_a": 60}),
    ("plate A 0 thick", {"plate_a": 0}),
    ("plate A -10 thick", {"plate_a": -10}),
    ("plate X-1 0 thick", {"plate_x1": 0}),
    ("mold 0 wide", {"mold_width": 0}),
    ("mold -200 wide", {"mold_width": -200}),
    ("clearance -1", {"insert_clear": -1}),
    ("risers wider than half the mold", {"riser_width": 120}),
    ("guide pins beside the plates", {"guide_pin_x": 130}),
    ("guide pins on the plates' edge", {"guide_pin_x": 98}),
    ("guide pins in the insert", {"guide_pin_x": 40, "guide_pin_y": 40}),
    ("guide pins 0 thick", {"guide_pin_dia": 0}),
    ("mold wider, screws left beside the risers", {"mold_width": 230}),
    ("screws beside the plates", {"screw_x1": 150}),
    ("screws all in the middle", {"screw_x1": 0}),
    ("screws deeper than plate B", {"screw_depth": 70}),
    ("screws into the insert", {"screw_depth": 40, "screw_x1": 72, "insert_width": 140, "insert_length": 130, "guide_pin_x": 85}),
    ("screws through the guide pins", {"screw_y": 95}),
    ("screw heads higher than the clamp plate", {"screw_head_height": 30}),
    ("screw heads thinner than the screws", {"screw_head_dia": 8}),
]


def by_hand(g):
    """Name -> (volume, box), from the sizes alone, for sizes that make sense."""
    def rod(d, h):
        return math.pi / 4 * d * d * h

    width, length, head = g["mold_width"], g["mold_length"], g["screw_head_height"]
    pocket = (g["insert_width"] + 2 * g["insert_clear"]) * (g["insert_length"] + 2 * g["insert_clear"])
    pin_holes = 4 * rod(g["guide_pin_dia"] + 2 * g["hole_clear"], 1)
    hole = rod(g["screw_dia"] + 2 * g["hole_clear"], 1)
    z = [0]
    for plate in ("clamp_bottom", "riser", "support_plate", "plate_b", "plate_x1", "plate_a", "clamp_top"):
        z.append(z[-1] + g[plate])

    def plate(i, volume, x0=-width / 2, x1=width / 2):
        return volume, [x0, -length / 2, z[i], x1, length / 2, z[i + 1]]

    riser = (g["riser_width"] * length - 2 * hole) * g["riser"]
    bodies = {
        "Bottom clamp plate": plate(0, width * length * g["clamp_bottom"] - 4 * rod(g["screw_head_dia"] + 2 * g["hole_clear"], head)
                                    - 4 * hole * (g["clamp_bottom"] - head)),
        "Riser left": plate(1, riser, x1=g["riser_width"] - width / 2),
        "Riser right": plate(1, riser, x0=width / 2 - g["riser_width"]),
        "Support plate": plate(2, (width * length - 4 * hole) * g["support_plate"]),
        "B plate": plate(3, (width * length - pin_holes) * g["plate_b"] - pocket * g["insert_b"] - 4 * rod(g["screw_dia"], g["screw_depth"])),
        "X-1 plate": plate(4, (width * length - pin_holes - pocket) * g["plate_x1"]),
        "A plate": plate(5, (width * length - pin_holes) * g["plate_a"] - pocket * g["insert_a"]),
        "Top clamp plate": plate(6, width * length * g["clamp_top"]),
        "Insert": (g["insert_width"] * g["insert_length"] * (g["insert_a"] + g["plate_x1"] + g["insert_b"]),
                   [-g["insert_width"] / 2, -g["insert_length"] / 2, z[4] - g["insert_b"], g["insert_width"] / 2, g["insert_length"] / 2, z[5] + g["insert_a"]]),
    }
    for i, (right, back) in enumerate(((1, 1), (1, -1), (-1, 1), (-1, -1)), 1):
        for name, x, y, d, volume, z0, z1 in (
            ("Guide pin", "guide_pin_x", "guide_pin_y", g["guide_pin_dia"], rod(g["guide_pin_dia"], z[6] - z[3]), z[3], z[6]),
            ("Clamping screw", "screw_x1", "screw_y", g["screw_head_dia"],
             rod(g["screw_head_dia"], head) + rod(g["screw_dia"], z[3] - head + g["screw_depth"]), 0, z[3] + g["screw_depth"]),
        ):
            x, y = right * g[x], back * g[y]
            bodies[f"{name} {i}"] = volume, [x - d / 2, y - d / 2, z0, x + d / 2, y + d / 2, z1]
    return bodies


def change(design, sizes, together):
    """Changes the sizes in a copy of the design; what SolidCraft then says and measures."""
    values = {k: f"{v} mm" for k, v in sizes.items()}
    changes = [{"changes": values}] if together else [{"name": k, "expression": v} for k, v in values.items()]
    script = {"commands": [{"command": "parameters.change", "params": c} for c in changes] + [
        {"command": "document.inspect", "params": {}},
        {"command": "inspect.measure", "params": {}},
        {"command": "inspect.holes", "params": {"body": "B plate"}},
    ]}
    with tempfile.TemporaryDirectory() as folder:
        path, reply = os.path.join(folder, "change.json"), os.path.join(folder, "reply.json")
        with open(path, "w") as f:
            json.dump(script, f)
        ran = subprocess.run(["solidcraft-cli", "run", path, "--in", design, "--results", "--allow-errors", "--quiet", "--json-out", reply],
                             capture_output=True, text=True)
        if not os.path.exists(reply):
            sys.exit(f"solidcraft-cli gave no reply: {ran.stderr}")
        with open(reply) as f:
            out = json.load(f)
    n = len(changes) - 1
    if isinstance(out, list):
        return out[n:], None
    # A step was refused: the change itself, or a look at a plate that is gone.
    return out["results"][n:], out["error"]["error"]


def compare(design, sizes, together=True):
    """(volume by hand, volume measured, what is wrong with the bodies, what SolidCraft says)"""
    replies, refused = change(design, sizes, together)
    if len(replies) < 2:
        return None, None, [], [f"refused: {refused}"]
    said = [f"{f['name']}: {f['error'] or f['warning']}" for f in replies[1]["timeline"] if f["error"] or f["warning"]]
    if refused:
        return None, None, ["no B plate"], said
    g = {p["name"]: p["value"] for p in replies[1]["params"] if not p["model"]}
    meant, made = by_hand(g), {b["name"]: b for b in replies[2]["bodies"]}
    wrong = [f"{n} should not be there" for n in made if n not in meant]
    for name, (volume, box) in meant.items():
        body = made.get(name)
        if body is None:
            wrong.append(f"{name} is missing")
        elif abs(body["volume_mm3"] - volume) > 1e-6 * abs(volume):
            wrong.append(f"{name} is {body['volume_mm3']:.1f} mm³, not {volume:.1f}")
        elif any(abs(a - b) > 1e-6 for a, b in zip(body["bbox"]["min"] + body["bbox"]["max"], box)):
            wrong.append(f"{name} is not in its place")
        elif body["kernel"]["shells"] != 1:
            wrong.append(f"{name} is in pieces")
    for x, y, d in ((g["guide_pin_x"], g["guide_pin_y"], g["guide_pin_dia"] + 2 * g["hole_clear"]), (g["screw_x1"], g["screw_y"], g["screw_dia"])):
        for at in ((x, y), (x, -y), (-x, y), (-x, -y)):
            if not any(math.dist(h["center"][:2], at) < 1e-6 and abs(h["diameter"] - d) < 1e-6 for h in replies[3]["holes"]):
                wrong.append(f"B plate has no {d:g} mm hole at {at}")
    return sum(v for v, _ in meant.values()), sum(b["volume_mm3"] for b in made.values()), wrong, said


def main():
    design, markdown = sys.argv[1], "--markdown" in sys.argv
    good = [(f"{k} = {v}", {k: v}) for k, v in ONE_BY_ONE.items()]
    good.append((", ".join(f"{k} = {v}" for k, v in TOGETHER.items()), TOGETHER))
    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(lambda c: compare(design, c[1]), good + SENSELESS))
        single = list(pool.map(lambda c: compare(design, c[1], together=False), SENSELESS))
    bad = 0
    for (name, _), (meant, made, wrong, said) in zip(good, results):
        ok = not wrong and not said
        bad += not ok
        numbers = ("| {} | {:.1f} | {:.1f} |" if markdown else "{}: by hand {:.1f}, measured {:.1f}").format(name, meant or 0, made or 0)
        print(numbers, "" if ok else f"WRONG {wrong} {said}")
    print()
    for (name, _), one, all_at_once in zip(SENSELESS, single, results[len(good):]):
        said, refused = one[3], all_at_once[3]
        bad += (not said) + (not refused or not refused[0].startswith("refused"))
        if markdown:
            print(f"| {name} | {'; '.join(said) or 'SILENT'} |")
        else:
            print(f"{name}\n    one by one: {said or 'SILENT'}, bodies: {one[2][:2]}\n    in one command: {refused or 'SILENT'}")
    print("\nproblems:", bad)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
