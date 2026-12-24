# PR3 step briefing: complex parts, honest limits, bounded budgets, lean calls

Status: **PR3a implemented on `pr3-complex-parts`** (SM-18, SM-12, SM-14 minimum, SM-15, SM-13 regression fixtures and `tools/pr3a_check.py`); **PR3b not started**. See the PR body for task evidence and checks.

Base: `main` at `f48209d` (MoldCraft 0.8.1, including PR #2 silicone mold, PR #26 component placement and the #27 tilted/crowned base fix for the casting mold).
Host target: SolidCraft **0.68.0** (`min_host_version` stays `0.68.0`).
Related: PR #2 follow-up review items; issue #20 (split `silicone_mold.rs` after this work); maintainer worklane in PR #28 (own modules, casting-only mesh #7).

## Goal

On SolidCraft 0.68.0, make MoldCraft reliable on complex and heavy parts:

- refuse impossible inputs **before editing** with a clear reason and fix;
- know how many host calls a run will spend **before it starts**;
- spend fewer calls per feature so complex molds fit the 256-call budget;
- handle hollow parts, stepped supports and heavy B-rep solids safely;
- stay inside the guest limits: 256 host calls, 30 s guest deadline, 20e9 fuel, 64 MiB memory.

## Decisions

- **Raw mesh bodies: guide only.** Mesh bodies cannot be boolean-cut on 0.68.0. Refuse early and point to **Convert Mesh** (Reduce Mesh first if needed), then pick the solid. No plugin-side conversion or reduced-copy workflow.
- **Stay on 0.68.0.** Retry, catching failed host commands and optional-step degradation are deferred until a release with #25682 and a `min_host_version` bump.
- **Two PRs:** **PR3a** correctness fixes first, then **PR3b** limits, budgets and call-lean construction.
- **No smarter automatic pulls in PR3.** That is the next feature PR after PR3.
- **Mould Maker ports kept:** `Runner` seam + fake host for native tests/bench, native MCP benchmark + Python invariant script, mesh test helpers (`revolve`/`box_mesh`/`add_cavity`), with MIT attribution (`THIRD_PARTY_NOTICES.md` + headers) and 0.68 verification. No dependency on Mould Maker and no copying its 0.41 workarounds.
- **Component placement is already handled by PR #26** (`component.list` + `occurrence.properties` in `host::part_mesh`); it is no longer part of PR3.

## PR3a: correctness fixes (first)

1. **Outline supported-face strips adjacent wall/boss (PR #2 regression).**
   `stepped-block.sc`, face 0, outline, 4 mm, plate, Tight: 40.3 ml before vs 36.1 ml now; insert sits against the boss; pour hole feeds only a 0.4 ml cap; Rectangular leaves the pour hole blind. Fix the keep-out/dilation in `flatten_support_faces` so it keeps the layer over the picked face without removing silicone from neighbouring walls/bosses. Add Tight and Rectangular fixtures.
2. **Floor-capped exposed pour side still ends on the part (SM-12).**
   `silicone-mold-block-exposed-top-floor-wall5` at (15, 10), Z 10: only vent edges touch the silicone (~3 mm²); a disc and plate behave the same; pouring from the other side works on the disc. Put the spout over the silicone ring beside the part (or require another pour side) and verify the fill path, not just hole position.
3. **Hollow cup reports disconnected silicone (SM-14 minimum).**
   `silicone-mold-cup-exposed-floor` leaves 15.5 ml inside the cup with no opening and the reply is silent. Capture the split reply/created bodies from the silicone cut and report disconnected silicone in the reply. Also check the cheap sealed-mold signal from the maintainer: after the split, `inspect.measure` reports the closed shells of each half, and a half with a closed hollow cannot release the part (fold into the same report where 0.68.0 supports it). A loose lump is a closed shell too: where the run joined separate lumps into the mold, the note says the half is in more than one piece or may hold a closed hollow, and claims a hollow only where it joined none. A general loose-core detector or fill/vent path is a stretch follow-up after a spike.
4. **Key-aware support-offset suggestion (SM-15).**
   An 8 mm offset in a 10 mm wall suggested 7 mm, at which a key on block face 2 does not fit. The wall rule alone limits the offset (7 mm in a 10 mm wall); a key the thicker silicone reaches is left out, with a note naming the offset that keeps it (a conservative analytic bound, 2.1 mm at the defaults).
5. **`lid.sc` default refusal hint (SM-19): deferred — no proven up-front pre-check.**
   Default settings fail inside a host command ("not a manifold solid"); `silicone_wall` 3 or 4 mm or the outline method works. Research found no reliable up-front method/size check from the measure/face data, and 0.68.0 is fail-fast, so the host error cannot be caught, reworded or test-built without risking valid parts. Revisit after a host release with catchable failures (#25682) or a proven up-front check; document the workaround in the PR/backlog.
6. **Regression coverage.**
   Add SM-13 stepped-block insert fixtures (1.5 and 3 mm, Tight and Rectangular) and MCP-script fill/interference checks. Update the affected PR #2 tests (`silicone-mold-block-exposed-top-floor-wall5.json`, `silicone-mold-cup-exposed-floor.json`).

## PR3b: limits, budgets and call-lean construction

### WL1 - Intake and mesh-body honesty

- Update `wit/plugin.wit` from host 0.68.0 for `control.usage()` (`run-usage`: fuel, host calls, guest elapsed/deadline).
- Detect mesh bodies from `inspect.measure` (`measured_by:"mesh"`, `face_types["mesh"]`, `faces` = triangle count) and refuse before `model.mesh`, `model.faces` or any edit. Validate all parts/targets before the first edit in every entry. **Exception (maintainer PR #28 comment):** leave the casting mold's intake out of this mesh-body refusal so casting-only mesh support #7 can convert a copy in `src/mesh_part.rs` (one call in `src/casting.rs`); apply the refusal to silicone-mold, injection-mold, silicone-box and mold-ports.
- Remove the old "make a reduced mesh copy and pick that" advice.
- Gate and cache `model.faces` on `kernel.faces`; avoid oversized face lists on heavy B-rep.
- Remove ignored MCP-only `summary: true` from in-plugin `inspect.measure` calls and fold double `names_only` reads into one.
- Calibrate a conservative high-face ceiling with a real 1,000-face solid; add a committed ~20k-triangle mesh refusal fixture plus a generated 70k/140k stress script.

### WL2-min - Budget guard and branch-accurate cost model

- Add a `control.usage()` wrapper and a pre-call guard in `host::run`/`host::step` for all entries, using the manifest host-call limit.
- Replace silicone-mold's `estimate_run_calls` with a branch-accurate plan: do not charge split pieces when doors/splits are off; count vents, finger notches, appearances, visibility, renames, specks, holes, reveal and preflight reads. Plan includes reads already spent, progress steps, selection/fit and cleanup.
- `planned_calls` is reported beside `host_calls`. Semantics: conservative upper bound for geometry-dependent paths; exact equality tested on deterministic paths. Refusal uses actual/lower-bound counts so a +1/+2 estimate can never falsely refuse a run that fits.
- Injection keeps its existing ray/slider/screw degradation policy (modeled or deliberately changed with tests). Casting-mold, silicone-box and mold-ports get the shared guard plus schema-max unit bounds rather than full cost models.
- Recover the exact 250-call and 6-vent + finger-notch reproducers before pinning targets; the current estimate already false-refuses a 6-vent + notch case and a 250-call working run.

### WL3-min - Call optimization and streamlined pipeline

- First run a 0.68.0 spike for `solid.pattern.rectangular`/`circular`: pattern-by-feature cuts, body templates, naming/colour semantics, volume parity and `FeatureResult.ms`. Add the commands to `runtime.commands` only if adopted.
- Silicone-mold:
  - batch progress `step` calls (each costs a host call);
  - merge/dedupe part profile reads, cache `model.faces`, `Survey`/`Columns`/outline slabs;
  - build one peg (core + ribs + head), pattern copies, merge into the insert in one combine;
  - pattern repeated single-body holes by feature (`features:[name]`, 2 calls) where positions are regular;
  - batch appearances by colour, use creator naming params (`body_name`, `body_names`/`keep_name_at`, `body_name_template`) instead of renames;
  - evaluate one sketch per slab with multiple loops + one extrude only if the complex fixture still needs it.
- Injection: batch `splitter_of` progress steps (`4` calls per ray today vs `3` assumed in the budget).
- Measure baseline first. At `7ce08bc` on 0.69.1: full standard outline = 133 calls, high = 193, high + smooth = 202 (layer-only formula 102). The earlier "<= 86 full run" target is withdrawn; re-baseline on 0.68.0 at `f59d83c` and set an explicit cut list.

### WL6-min - Verification and docs

- Add an MCP invariant script (`tools/budget_check.py` or similar): checks `result.host_calls == usage.host_calls`, `planned_calls` bounds, `<= 256`, guest time/fuel within limits, fill/interference, undo/redo and untouched design on error; runs generated 70k/140k mesh checks.
- Keep native test seam/bench and mesh test helpers from the Mould Maker ports; real guest usage comes from `plugin.run`/`plugin test` (`expect.reply.usage`).
- Update the 12 exact `host_calls` pins on curved-support fixtures and the support-refused fixture (the 4-face/stake/8-piece case should become a success case; add a genuinely over-budget fixture).
- Docs: fix "30 to 60 seconds" vs 30 s guest deadline, "20 slabs ... at most 16,384 triangles", mesh-body refusal/Convert Mesh (casting mold excluded for #7), 32 slabs, tiers/call-lean rules. Preview is supported; do not list it as broken. Bump `plugin.json` and `solidcraft-workshop.json` versions together from 0.8.1.

## Deferred / not in PR3

- Raw mesh molding, reduced-mesh copies or automatic conversion.
- Boolean retry, readable kernel errors and optional-step degradation (post-#25682 host).
- `offset_face` prediction/fallback (unless a reliable up-front pre-check is proven).
- Smarter automatic pulls for the door sweep (separate feature PR after PR3).
- All-five full cost models, all-entry plan/execute split, component placement (done in PR #26), issue #20 file split, upstream issue draft, native Rust bench beyond the kept Mould Maker tooling ports.
- Full WL4 heavy-part auto-tier: measure guest usage on the 1,000-face solid and corner sweep first; optimize `outline::slabs` only if profiling shows it is hot, and add a tier only if data shows the standard plan still misses the guest limits.

## Checks for implementation PRs

- `cargo test`
- `scripts/build.ps1` (or `scripts/build.sh`)
- `solidcraft-cli plugin check dist/solidcraft-mold`
- `python tools/dialog_check.py plugin.json`
- `solidcraft-cli plugin test dist/solidcraft-mold --require-cases` on 0.68.0
- `python tools/pr3a_check.py --pkg dist/solidcraft-mold` (PR3a fill-path/probe/interference checker on 0.69.1 and the official 0.68.0 CLI)
- MCP invariant script for budgets, fill paths, interference, undo/redo and generated fixtures (extend `tools/pr3a_check.py` in PR3b WL6-min)

Local CLI is 0.69.1 while CI is 0.68.0; every measured call count and usage assertion must be re-verified on 0.68.0 before locking targets.

## Main risks to prove by spike

1. Pattern semantics/timing on 0.68.0 (pattern-by-feature cuts, stake holes, body templates, naming/colour).
2. 1,000-face curved B-rep acceptance: `model.mesh` triangle count is not observable before calling; keep a conservative refusal ceiling.
3. SM-14 disconnected-silicone detection: try cheap split-reply/`kernel.shells` signals before designing a geometric detector.
4. SM-19: only an up-front pre-check can satisfy it on fail-fast 0.68.0.
5. Exact 250-call and 6-vent + notch reproducers are not in the repo yet; recover them before pinning budget targets.
