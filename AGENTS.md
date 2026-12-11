# Working on Mold Maker (for people and coding agents)

This is a SolidCraft command plugin, written in Rust and built to WebAssembly. It builds a
two-part casting mold around a part in the open design using SolidCraft's own commands.
README.md says what it does; the module comments say how. Open issues are the work to pick up.

- `src/plan.rs`: the layout from numbers alone (parting height, spout and vent columns, keys,
  bolt holes, undercuts, wall check). No host calls, so it is unit tested natively.
- `src/mold.rs`: runs the plan through SolidCraft's commands (`solid.box`, `solid.combine`,
  `solid.split_body`, `solid.sphere`, `solid.cylinder`, `inspect.classify_points`…). Every
  command it calls must be listed in `plugin.json`'s `runtime.commands`.

## Set up

- Rust stable with the `wasm32-unknown-unknown` target (`rust-toolchain.toml` asks rustup for it).
- `wasm-tools` (`cargo install wasm-tools`).
- `solidcraft-cli` 0.61.0 or later, from a SolidCraft release.

## Check your work: all of these must pass before you commit

```sh
cargo test                                             # the layout's unit tests
scripts/build.sh                                       # builds dist/solidcraft-mold(.zip); scripts\build.ps1 on Windows
solidcraft-cli plugin check dist/solidcraft-mold       # manifest and component
solidcraft-cli plugin test dist/solidcraft-mold --require-cases
```

`plugin test` runs every case in `tests/` inside SolidCraft's real plugin sandbox, on the test
parts there, and checks the reply and the resulting bodies. `--out DIR` keeps each result as a
design; `solidcraft-cli snapshot DIR/<case>.sc --out shot.png --view iso` draws it, and
`--section y=0 --view back` cuts it open.

## Rules

- **Add a test for what you fix**: a part made by a command script in `tools/parts/` (rebuild the
  `.sc` files with `tools/make_test_parts.sh`) and a `tests/<name>.json` case, or a unit test in
  `plan.rs`. Where a volume can be worked out by hand (a box mold with no extras), check it.
- **The part is never changed.** The cavity is a copy; the part is only hidden.
- **One run is one undo step and a failure changes nothing**: return an error rather than leave
  half a mold. Refuse what can't work with the reason and the fix, in the user's words (a wall too
  thin for the keys says how thick it must be).
- Pure-Rust dependencies only, that build for `wasm32-unknown-unknown` with no imports.
- One issue per pull request; say in it which checks you ran.
