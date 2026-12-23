#!/usr/bin/env sh
# Rebuilds the test parts in tests/ from the command scripts in tools/parts/.
set -eu
cd "$(dirname "$0")/.."
# Set SOLIDCRAFT_CLI (for example to the CI version's solidcraft-cli) so the saved .sc files
# stay in the format older SolidCraft releases read and no newer-format warnings appear.
CLI="${SOLIDCRAFT_CLI:-solidcraft-cli}"
# The mesh parts' scripts insert OBJ files, written here first.
python3 tools/make_mesh_parts.py target/mesh-parts
for script in tools/parts/*.json; do
  name=$(basename "$script" .json)
  "$CLI" run "$script" --save "tests/$name.sc" --quiet
  echo "tests/$name.sc"
done
