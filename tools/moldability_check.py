#!/usr/bin/env python3
"""Checks "Check the part first" with real installs of MoldCraft and Moldability (#16).

`solidcraft-cli plugin test` installs only the plugin under test, so the cases in tests/ can only show
MoldCraft without Moldability. This installs both in a scratch folder, with settings of its own, and
runs: missing, not approved, older, ready but no folder, a wrong folder, approved with the issue's
three parts, the same check in the build tools (and that the molds are the same with and without
it), molds whose parting, insert or filled hollow frees what Moldability sees held on the bare part
(and one that really holds), Moldability taken away again, and a folder that no longer works. Each
reply's count of host calls is compared with SolidCraft's own.

    python3 tools/moldability_check.py MOLDABILITY.zip OLDER.zip [solidcraft-cli]

after scripts/build.sh. MOLDABILITY.zip needs the entry `check-part` (0.3.8 or newer); OLDER.zip is a release
without it, such as 0.3.7. Nothing outside the scratch folder is read or changed.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
PACKAGE = os.path.join(ROOT, "dist", "solidcraft-mold")
bad = 0


def expect(what, ok, got=None):
    global bad
    bad += not ok
    print(("ok    " if ok else "WRONG ") + what + ("" if ok else f": {json.dumps(got)[:1500]}"))


class Lab:
    """A plugins folder and a settings folder, thrown away at the end."""

    def __init__(self, cli, top, name, mold, groups=("plugin",)):
        self.cli, self.dir = cli, os.path.join(top, name)
        self.plugins = os.path.join(self.dir, "plugins")
        os.makedirs(self.plugins)
        self.env = dict(os.environ, SOLIDCRAFT_SETTINGS_DIR=os.path.join(self.dir, "settings"))
        self.hash = self.install(mold, {"command_groups": list(groups), "folders": []})

    def exec(self, command, args, design=None, save=None):
        a = [self.cli, "--plugins-dir", self.plugins, "--keep-plugin-approvals", "exec"]
        a += (["--in", design] if design else []) + (["--save", save] if save else [])
        r = subprocess.run(a + [command, json.dumps(args)], capture_output=True, text=True, env=self.env, timeout=900)
        try:
            out = json.loads(r.stdout)
        except ValueError:
            out = None
        return r.returncode, out, r.stderr.strip()

    def install(self, path, approve=None):
        rc, dry, err = self.exec("plugin.install", {"path": path, "dry_run": True})
        assert rc == 0, err
        args = {"path": path, "approval": dry["approval"], "archive": dry["archive"], "replace": True}
        if approve is not None:
            args["approve"] = approve
        rc, _, err = self.exec("plugin.install", args)
        assert rc == 0, err
        return dry["approval"]

    def moldability(self, path):
        """Approved with its memory alone: the check needs no command group and no folder."""
        return self.install(path, {"command_groups": [], "folders": [], "memory_mib": 512})

    def kept(self, **change):
        """What MoldCraft keeps in its user settings, changed first if asked to."""
        path = os.path.join(self.env["SOLIDCRAFT_SETTINGS_DIR"], "plugin-user-data", "solidcraft-mold.json")
        with open(path) as f:
            text = f.read()
        for old, new in change.values():
            text = text.replace(old, new)
        if change:
            with open(path, "w") as f:
                f.write(text)
        return text

    @property
    def folder(self):
        return os.path.join(self.plugins, "moldability")

    def run(self, entry, design, save=None, **params):
        """The entry's reply, or a text with the error that ended the run."""
        path = os.path.join(self.plugins, "solidcraft-mold")
        args = {"path": path, "approval": self.hash, "entry": entry, "params": params, "named": True}
        rc, out, err = self.exec("plugin.run", args, os.path.join(ROOT, "tests", design + ".sc"), save)
        if rc or not out:
            return err
        r = out["result"]
        r["_calls"] = out["usage"]["host_calls"]
        # SolidCraft also counts reading and writing the settings, at most twice in a run.
        if "moldability" in r and not 0 <= r["_calls"] - r.get("host_calls", r["_calls"]) <= 2:
            expect(f"{entry} on {design} counts its host calls as SolidCraft does", False, [r["host_calls"], r["_calls"]])
        return r


class Session:
    """Runs one after another in one session, as in the app: `plugin.last_failure` lasts as long as it."""

    def __init__(self, lab, design):
        self.lab, self.n = lab, 0
        a = [lab.cli, "--plugins-dir", lab.plugins, "--keep-plugin-approvals", "mcp", "--headless"]
        a += ["--in", os.path.join(ROOT, "tests", design + ".sc")]
        self.p = subprocess.Popen(a, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=lab.env)
        info = {"name": "moldability-check", "version": "1"}
        self.ask("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": info})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.p.kill()
        self.p.wait()

    def send(self, message):
        self.p.stdin.write(json.dumps(message) + "\n")
        self.p.stdin.flush()

    def ask(self, method, params):
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        while True:
            r = json.loads(self.p.stdout.readline())
            if r.get("id") == self.n:
                return r["result"]

    def run(self, entry, **params):
        """As Lab.run, on what the runs before left in the design."""
        path = os.path.join(self.lab.plugins, "solidcraft-mold")
        args = {"path": path, "approval": self.lab.hash, "entry": entry, "params": {"body": ["Body1"], **params}, "named": True}
        r = self.ask("tools/call", {"name": "call_command", "arguments": {"id": "plugin.run", "params": args}})
        text = r["content"][0]["text"]
        return text if r.get("isError") else json.loads(text)["result"]


def zipped(folder, out):
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for root, dirs, files in os.walk(folder):
            if root == folder:
                dirs[:] = [d for d in dirs if d != "tests"]
            for f in files:
                z.write(os.path.join(root, f), os.path.relpath(os.path.join(root, f), folder))
    return out


def severities(reply):
    return [f["severity"] for f in reply["findings"]] if isinstance(reply, dict) and "findings" in reply else reply


def bodies(cli, design):
    r = subprocess.run([cli, "eval", design], capture_output=True, text=True)
    out = json.loads(r.stdout)
    return [(b["name"], round(b["volume_mm3"], 3)) for b in out["bodies"]]


def main():
    new, old = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    cli = sys.argv[3] if len(sys.argv) > 3 else "solidcraft-cli"
    top = tempfile.mkdtemp(prefix="moldcraft-check-")
    try:
        mold = zipped(PACKAGE, os.path.join(top, "moldcraft.zip"))
        lab = lambda name: Lab(cli, top, name, mold)
        status = lambda r: r.get("status") if isinstance(r, dict) else r
        box, thin, window = "box-straight-walls", "box-thin-walls", "box-side-window"

        a = lab("missing")
        r = a.run("check-part", box)
        expect("missing: a normal reply that says where to get it", status(r) == "missing" and "github.com" in r["summary"], r)

        a = Lab(cli, top, "may-not-run-plugins", mold, groups=())
        a.moldability(new)
        r = a.run("casting-mold", box)
        expect("MoldCraft may not run plugins: the tools work as before", isinstance(r, dict) and "moldability" not in r, r)

        a = lab("not-approved")
        a.install(new)
        r = a.run("check-part", box, moldability_folder=a.folder)
        expect("not approved: a normal reply", status(r) == "not_approved", r)

        a = lab("older")
        a.moldability(old)
        r = a.run("check-part", box, moldability_folder=a.folder)
        expect("older: a normal reply that says to update", status(r) == "older" and "update" in r["summary"], r)

        a = lab("installed")
        a.moldability(new)
        plain = {}
        for entry, design in (("casting-mold", box), ("injection-mold", window), ("injection-mold", thin), ("shell-mold", "block"), ("silicone-mold", box)):
            save = os.path.join(top, f"plain-{entry}-{design}.sc")
            r = a.run(entry, design, save)
            expect(f"{entry} on {design} before the button was used: as without Moldability", isinstance(r, dict) and "moldability" not in r, r)
            plain[entry, design] = (r, bodies(cli, save))
        r = a.run("check-part", box)
        expect("approved, no folder: a normal reply that asks for it", status(r) == "folder_needed", r)
        r = a.run("check-part", box, moldability_folder="/somewhere/else")
        expect("a folder that is not Moldability's: a normal reply", status(r) == "wrong_folder", r)
        r = a.run("check-part", "empty", moldability_folder=a.folder)
        expect("a design without a body: a normal reply", status(r) == "part", r)

        for design, worst, words in ((thin, "will_fail", "thinner than pp fills"), (box, "costly", "without enough draft"), (window, "will_fail", "cannot release")):
            r = a.run("check-part", design, moldability_folder=a.folder)
            ok = isinstance(r, dict) and r["checked"] is True and severities(r)[0] == worst and words in r["notes"][0]
            expect(f"{design}: {worst}, in plain words", ok, r)
            if ok:
                print("        " + r["summary"], *r["notes"], sep="\n        ")
                order = ["unsafe", "will_fail", "costly", "note"]
                expect("  worst first", severities(r) == sorted(severities(r), key=order.index), severities(r))
                expect("  the draft angles are said", r["draft_used"] == {"outside_deg": 0.5, "inside_deg": 1.0} and any("0.5° outside, 1° inside" in n for n in r["notes"]), r)
        r = a.run("check-part", box)
        expect("the folder is needed only once", isinstance(r, dict) and r["checked"] is True, r)

        for (entry, design), (before, made) in plain.items():
            save = os.path.join(top, f"checked-{entry}-{design}.sc")
            r = a.run(entry, design, save)
            ok = isinstance(r, dict) and r["moldability"]["checked"] and r["notes"][0].startswith("Moldability ")
            expect(f"{entry} on {design}: the findings come first in its notes", ok, r)
            if ok:
                print(f"        host calls {before['_calls']} -> {r['_calls']};", " | ".join(r["notes"][:2]))
                expect("  the bodies are the same as without the check", bodies(cli, save) == made, [bodies(cli, save), made])
        r = a.run("injection-mold", window)
        ok = isinstance(r, dict) and bool(r["side_actions"]) and r["undercuts"] == [] and severities(r["moldability"])[0] == "costly"
        expect("a window that a side action frees costs money, and is no failure", ok, r)
        r = a.run("injection-mold", window, side_actions=False)
        ok = isinstance(r, dict) and bool(r["undercuts"]) and severities(r["moldability"])[0] == "will_fail"
        expect("  without side actions it is one", ok, r)
        r = a.run("casting-mold", box, check_first=False)
        expect("the check turned off in a tool", isinstance(r, dict) and "moldability" not in r, r)

        # Moldability finds an undercut on the bare part with a flat parting; these molds have none
        # (each half was moved off its part in steps and shared nothing with it).
        free = [
            ("injection-mold", "knob-on-nut", {"body": ["Knob"], "insert": ["Nut"]}, "the insert fills"),
            ("injection-mold", "handle-with-a-grip", {"body": ["Grip"], "insert": ["Handle"], "insert_material": "plastic"}, "the insert fills"),
            ("shell-mold", "float-hollow", {"keys": False, "bolts": False}, "hollow is filled"),
            ("casting-mold", "pawn", {"pull": "X"}, "disagree"),
            ("shell-mold", "pawn", {"pull": "X"}, "disagree"),
            ("injection-mold", "pawn", {"pull": "X", "parting": "widest"}, "disagree"),
            ("injection-mold", "tube", {}, "follows the outline"),
        ]
        for entry, design, params, why in free:
            r = a.run(entry, design, **params)
            found = r["moldability"]["findings"] if isinstance(r, dict) and "moldability" in r else None
            under = [f for f in found or [] if f["rule"] in ("MOLD-UNDERCUT", "MOLD-STRIP")]
            ok = bool(under) and all(f["severity"] == "note" and why in f["fix"] for f in under)
            expect(f"{entry} on {design}, which opens: Moldability's undercut is a note that says why", ok, r)
            expect("  its notes name no failure", ok and not any(n.startswith("Will fail") and "release" in n for n in r["notes"]), r)
        # Parted at the mark's underside, the top half has 0.6 mm of mold under the whole part.
        r = a.run("shell-mold", "taper-raised-mark", part_wall=0.5, parting="height", parting_height=0)
        ok = isinstance(r, dict) and r["undercuts"] == [] and severities(r["moldability"])[0] == "will_fail"
        expect("a mold that does hold, too shallow for its own survey: still a failure", ok, r)
        # A 1200 mm rod whose own survey finds the undercut: the note never says otherwise.
        r = a.run("shell-mold", "rod-1200-turned", part_wall=0.5, parting="height", parting_height=345)
        ok = isinstance(r, dict) and bool(r["undercuts"]) and severities(r["moldability"])[0] == "will_fail"
        expect("a mold that reports an undercut itself: Moldability's stays a failure", ok, r)
        r = a.run("check-part", "pawn", pull="X")
        expect("the button too: no failure for a part that opens", isinstance(r, dict) and r["checked"] and "will_fail" not in severities(r), r)

        r = a.run("injection-mold", box, parting="middle", shrink=2, pull="Y")
        ok = isinstance(r, dict) and r["moldability"]["pull"] == "+Y" and r["moldability"]["parting"] == [{"part": "Body1", "at": 0.0}]
        expect("the pull and the parting are the mold's, as a coordinate of the part", ok, r["moldability"] if isinstance(r, dict) else r)

        # A folder that does not work ends the run that tries it. The next one in the session knows.
        gone = a.folder.replace("plugins", "gone")
        asked = lambda r: status(r["moldability"]) if isinstance(r, dict) and "moldability" in r else status(r)
        with Session(a, box) as s:
            r = s.run("check-part", moldability_folder=gone)
            expect("a wrong folder typed in the button ends that run", isinstance(r, str) and "plugin.run" in r, r)
            r = s.run("casting-mold")
            expect("  and the next mold still uses the good one", asked(r) == "ready", r)
            s.run("check-part", moldability_folder=gone)
            r = s.run("check-part")
            expect("  and so does the button", isinstance(r, dict) and r["checked"] is True, r)
        for first in ("check-part", "casting-mold"):
            for between in (None, "sand-frames", "silicone-mold"):
                a.run("check-part", box, moldability_folder=a.folder)
                a.kept(folder=(a.folder, gone))
                with Session(a, box) as s:
                    r = s.run(first)
                    expect(f"the kept folder has moved: {first} ends with an error", isinstance(r, str) and "plugin.run" in r, r)
                    if between:
                        r = s.run(between)
                        expect(f"  then {between} works", isinstance(r, dict), r)
                    r = s.run(first)
                    wanted = "folder_needed" if first == "check-part" else None if between else "last_check_failed"
                    expect(f"  then {first} works", isinstance(r, dict) and asked(r) == wanted, r)
                r = a.run("casting-mold", box)
                expect("  and so do molds in a later session", isinstance(r, dict) and "moldability" not in r, r)
        r = a.run("check-part", box, moldability_folder=a.folder)
        expect("the folder given again works", isinstance(r, dict) and r["checked"] is True, r)

        a.exec("plugin.revoke", {"id": "moldability"})
        r = a.run("casting-mold", box)
        expect("approval taken back: the mold is made, with one line", isinstance(r, dict) and r["moldability"]["status"] == "not_approved", r)
        a.exec("plugin.remove", {"id": "moldability"})
        r = a.run("casting-mold", box)
        expect("Moldability removed: the mold is made, with one line", isinstance(r, dict) and r["moldability"]["status"] == "missing", r)
    finally:
        shutil.rmtree(top, ignore_errors=True)
    print("wrong:", bad)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
