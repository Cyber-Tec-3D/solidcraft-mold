#!/usr/bin/env python3
"""Write the package's plugin.json: compact, with field definitions that several tools repeat
shared once in a top-level "$defs" (SolidCraft 0.68.0 inlines "$ref": "#/$defs/<name>" when it
loads the manifest, keys beside the "$ref" winning over the definition's). SolidCraft refuses a
manifest over 128 KiB; the repo's plugin.json stays indented and whole, to read and edit.

    python3 tools/compact_manifest.py plugin.json dist/solidcraft-mold/plugin.json

It checks its own work: the written manifest, expanded the way SolidCraft expands it, must equal
plugin.json exactly, or it stops with an error.
"""

import json
import sys


def dump(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def share(manifest):
    """The manifest with repeated fields made "$ref"s to shared definitions, where that is shorter."""
    entries = manifest["runtime"]["entries"]
    uses = {}
    for entry in entries:
        for key, field in entry["input_schema"].get("properties", {}).items():
            uses.setdefault(key, []).append(field)
    defs = {}
    for key, fields in uses.items():
        if len(fields) < 2 or any(not isinstance(f, dict) or "$ref" in f for f in fields):
            continue
        ref = "#/$defs/" + key
        best = None
        for base in fields:
            # A field can only add or change keys beside its "$ref", not take the base's away.
            if any(k not in f for f in fields for k in base):
                continue
            cost = len(dump({key: base})) + 1
            for f in fields:
                cost += len(dump(dict({"$ref": ref}, **{k: v for k, v in f.items() if base.get(k) != v})))
            if best is None or cost < best[0]:
                best = (cost, base)
        if best is not None and best[0] < sum(len(dump(f)) for f in fields):
            defs[key] = best[1]
    if not defs:
        return manifest
    out = json.loads(json.dumps(manifest))
    for entry in out["runtime"]["entries"]:
        props = entry["input_schema"].get("properties", {})
        for key in list(props):
            if key in defs:
                base = defs[key]
                props[key] = dict({"$ref": "#/$defs/" + key}, **{k: v for k, v in props[key].items() if base.get(k) != v})
    shared = {"$defs": defs}
    shared.update(out)
    return shared


def expand(manifest):
    """SolidCraft's own expansion (craft-plugin's schema_refs): each "$ref" replaced by its
    definition, with the keys beside it winning; the "$defs" dropped."""
    manifest = json.loads(json.dumps(manifest))
    defs = manifest.pop("$defs", {})

    def resolve(value):
        if isinstance(value, list):
            return [resolve(v) for v in value]
        if isinstance(value, dict):
            if "$ref" in value:
                name = value["$ref"].removeprefix("#/$defs/")
                merged = dict(resolve(defs[name]))
                merged.update({k: v for k, v in value.items() if k != "$ref"})
                value = merged
            return {k: (v if k in ("const", "default", "enum", "examples", "x-solidcraft-defaults") else resolve(v)) for k, v in value.items()}
        return value

    for entry in manifest["runtime"]["entries"]:
        schema = entry.get("input_schema")
        if isinstance(schema, dict):
            entry["input_schema"] = {k: resolve(v) for k, v in schema.items()}
    return manifest


def main():
    src, dst = sys.argv[1], sys.argv[2]
    with open(src, encoding="utf-8") as f:
        manifest = json.load(f)
    shared = share(manifest)
    back = expand(shared)
    # The properties keep their order (the dialog's order); within a field order doesn't matter.
    for e, b in zip(manifest["runtime"]["entries"], back["runtime"]["entries"]):
        if list(e["input_schema"].get("properties", {})) != list(b["input_schema"].get("properties", {})):
            sys.exit(f"compact_manifest: {e['name']}'s fields came back in another order")
    if back != manifest:
        sys.exit("compact_manifest: the shared manifest does not expand back to plugin.json")
    with open(dst, "w", encoding="utf-8") as f:
        f.write(dump(shared))
    print(f"plugin.json in the package: {len(dump(shared).encode('utf-8'))} bytes, {len(shared.get('$defs', {}))} shared fields (compact alone: {len(dump(manifest).encode('utf-8'))})")


if __name__ == "__main__":
    main()
