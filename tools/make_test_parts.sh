#!/usr/bin/env sh
# Rebuilds the test parts in tests/ from the command scripts in tools/parts/.
set -eu
cd "$(dirname "$0")/.."
# The mesh parts' scripts insert OBJ files, written here first.
python3 tools/make_mesh_parts.py target/mesh-parts
for script in tools/parts/*.json; do
  name=$(basename "$script" .json)
  solidcraft-cli run "$script" --save "tests/$name.sc" --quiet
  echo "tests/$name.sc"
done
