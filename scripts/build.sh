#!/usr/bin/env sh
# Builds the plugin into dist/<id>/, the package folder, and dist/<id>.zip, the file you install
# and release. The zip holds the package without its tests. <id> is plugin.json's "id".
set -eu
cd "$(dirname "$0")/.."

id=$(sed -n 's/^  "id": *"\([^"]*\)".*/\1/p' plugin.json)
if [ -z "$id" ]; then
  echo 'plugin.json has no "id" line' >&2
  exit 1
fi

cargo build --release --target wasm32-unknown-unknown
rm -rf "dist/$id" "dist/$id.zip"
mkdir -p "dist/$id"
wasm-tools component new target/wasm32-unknown-unknown/release/plugin.wasm -o "dist/$id/plugin.wasm"
# The package's plugin.json without the indentation, and with the fields several tools repeat
# shared once ("$defs"): SolidCraft refuses a manifest over 128 KiB. plugin.json in the repo stays
# indented and whole to read and edit; the tool checks the package's copy expands back to it.
python3 tools/compact_manifest.py plugin.json "dist/$id/plugin.json"
size=$(wc -c < "dist/$id/plugin.json")
echo "plugin.json in the package: $size bytes (SolidCraft takes 131072 at most)"
if [ "$size" -gt 117964 ]; then
  echo "::warning::plugin.json in the package is $size bytes, over 90% of SolidCraft's 128 KiB: shorten long field descriptions"
fi
cp -R tests "dist/$id/"
# Files plugin.json refers to, such as icons, go in assets/ and ship in the zip.
if [ -d assets ]; then cp -R assets "dist/$id/"; fi
# The licenses of the code we use have to go with every copy.
cp THIRD_PARTY_NOTICES.md "dist/$id/"
(cd "dist/$id" && zip -qr "../$id.zip" . -x 'tests/*')

# In GitHub Actions, later steps read the id from PLUGIN_ID.
if [ -n "${GITHUB_ENV:-}" ]; then echo "PLUGIN_ID=$id" >> "$GITHUB_ENV"; fi
echo "Built dist/$id/ and dist/$id.zip"
