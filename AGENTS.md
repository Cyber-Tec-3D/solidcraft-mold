# Working on Mold Maker (for people and coding agents)

This is a SolidCraft command plugin, written in Rust and built to WebAssembly. It builds molds
around a part in the open design using SolidCraft's own commands: a casting mold, an injection
mold's core and cavity inserts, and a silicone pour box. README.md says what they do; the module
comments say how. Open issues are the work to pick up.

No host calls, unit tested natively:
- `src/plan.rs`: layout from numbers (parting height, spout and vent columns, keys, bolt holes,
  wall check).
- `src/mesh.rs`: the part's triangles (`model.mesh`): vertical columns through it, how far it
  reaches each way, draft.
- `src/survey.rs`: a grid of columns through the part: widest section, tops, bottoms, undercuts.
- `src/parting.rs`: the parting surface that follows the outline (rays, sections, heights;
  rim steps smoothed so facet noise doesn't fold the loft; heights between rays curved like the
  loft).
- `src/layout.rs`: several cavities, runners, shot and clamp numbers, side actions' blocks,
  slivers (`SLIVER_MM3`).
- `src/slots.rs`: where each cavity goes (which part, turned, moved), and mapping points and
  ways between the part and the mold.
- `src/base.rs`: the mold base's plates and pins.

Ribbon icons: `assets/icons/*.svg`, drawn by `tools/make_icons.py` in the app's icon subset and
colour roles (`plugin check` warns about anything outside it). Each ribbon slot has its own `label`.

Host calls (every command used must be in `plugin.json`'s `runtime.commands`):
- `src/host.rs` (helpers), `src/features.rs` (spout, keys, bolts, reports), `src/casting.rs`,
  `src/injection.rs`, `src/silicone.rs`: one entry each.

A run may make at most 256 host calls: the curved split takes 3 per ray (up to 36, shared by a
family's parts), and `injection::make` budgets the rays from what else the run needs (keep its
estimate honest when you add steps: the sweep of combinations in the tests runs close to 256). A failed command ends the
run: don't call one to see if it works, and choose anything that can be refused (a mesh's
fineness) up front.

## Set up

- Rust stable with the `wasm32-unknown-unknown` target (`rust-toolchain.toml` asks rustup for it).
- `wasm-tools` (`cargo install wasm-tools`).
- `solidcraft-cli` 0.61.0 or later, from a SolidCraft release.

## Check your work: all of these must pass before you commit

```sh
cargo test                                             # the layout's unit tests
scripts/build.sh                                       # builds dist/solidcraft-mold(.zip); scripts\build.ps1 on Windows
solidcraft-cli plugin check dist/solidcraft-mold       # manifest and component
python3 tools/dialog_check.py plugin.json              # every dialog drawable in the app
solidcraft-cli plugin test dist/solidcraft-mold --require-cases
```

`plugin test` runs every case in `tests/` inside SolidCraft's real plugin sandbox, on the test
parts there, and checks the reply and the resulting bodies. `--out DIR` keeps each result as a
design; `solidcraft-cli snapshot DIR/<case>.sc --out shot.png --view iso` draws it, and
`--section y=0 --view back` cuts it open.

## Rules

- **Add a test for what you fix**: a part made by a command script in `tools/parts/` (rebuild the
  `.sc` files with `tools/make_test_parts.sh`) and a `tests/<name>.json` case, or a unit test.
  Rebuild (`scripts/build.sh`) before `plugin test`: it tests the package, cases included. Where a volume can be worked out by hand (a box mold with no extras), check it.
- **SolidCraft quirks**: a body renamed to the name of one a join took away comes out "Body1"
  (so working copies get names never used as final ones); sketches a plugin makes can't be
  hidden; faces lying on each other fail booleans (keep surfaces off the part's faces); a loft
  through many sections kinks where neighbouring sections change abruptly (keep their points
  few and their heights smooth); `body.remove_history` refuses bodies sharing steps both ways
  (remove the splitter's history, not the inserts'); an intersection that leaves nothing ends the
  run (a cut that takes nothing only warns), so find out first (`inspect.classify_points`).
- **The part is never changed.** The cavity is a copy; the part is only hidden.
- **One run is one undo step and a failure changes nothing**: return an error rather than leave
  half a mold. Refuse what can't work with the reason and the fix, in the user's words (a wall too
  thin for the keys says how thick it must be).
- Pure-Rust dependencies only, that build for `wasm32-unknown-unknown` with no imports.
- One issue per pull request; say in it which checks you ran.
