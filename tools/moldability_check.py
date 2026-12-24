#!/usr/bin/env python3
"""Checks "Check the part first" with real installs of MoldCraft and Moldability (#16).

`solidcraft-cli plugin test` installs only the plugin under test, so the cases in tests/ can only show
MoldCraft without Moldability. This installs both in a scratch folder, with settings of its own, and
runs: missing, not approved, older, ready but no folder, a wrong folder, approved with the issue's
three parts, the same check in the build tools (and that the molds are the same with and without
it), Moldability taken away again, and a folder that no longer works.

    python3 tools/moldability_check.py MOLDABILITY.zip OLDER.zip [solidcraft-cli]

after scripts/build.sh. MOLDABILITY.zip needs the entry `check-part`; OLDER.zip is a release without
it, such as 0.3.7. Nothing outside the scratch folder is read or changed.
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
        out["result"]["_calls"] = out["usage"]["host_calls"]
        return out["result"]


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
        r = a.run("casting-mold", box, check_first=False)
        expect("the check turned off in a tool", isinstance(r, dict) and "moldability" not in r, r)

        r = a.run("injection-mold", box, parting="middle", shrink=2, pull="Y")
        ok = isinstance(r, dict) and r["moldability"]["pull"] == "+Y" and r["moldability"]["parting"] == [{"part": "Body1", "at": 0.0}]
        expect("the pull and the parting are the mold's, as a coordinate of the part", ok, r["moldability"] if isinstance(r, dict) else r)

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
