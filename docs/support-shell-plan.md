# Issue #29: support shell for a finished silicone mold — plan and result

Status: **implemented (phases 1-3 and polish in this PR).** Claimed by @usulrasolas.
Base: `main` at `f48209d` (MoldCraft 0.8.1 -> 0.9.0, SolidCraft 0.68.0 minimum).
Related: #2 (silicone mold), #20 (split `silicone_mold.rs`), open drafts #28 and #34.

## Goal

A rigid cradle for a cured silicone mold made by `silicone-mold` (or another silicone copy),
so the silicone can be used on its own once the mother mold comes off: it sits level on the
bench with its pour side up and the pour opening clear, supports the sides and base, does not
bond to or intersect the silicone, and lets the silicone go in and come out without force.

Scope guard: the run only creates shell bodies (`Support shell`, or `Support shell A` and
`Support shell B` when split). The picked silicone, any attached inserts and everything else in
the design keep their geometry, placement and volume, checked before and after. No new host
commands or permissions; every run stays inside the 256-call budget and refuses before editing
if it cannot.

## Decisions (agreed in the walkthrough)

| # | Decision | Agreed choice |
|---|---|---|
| D1 | Entry point | Separate `support-shell` entry reading a finished silicone body (option B). |
| D2 | What it fits | Standalone cured silicone **plus optional attached inserts** (`inserts`): backing/plate inserts or loose inserts kept with the silicone are fitted as one assembly and left untouched. Mother mold halves, doors, lid and removed loose inserts stay out. |
| D3 | Pour sides | All six world sides: floor opposite `pour_from`, rim open at the pour side, shell built around the silicone in place. Only `+Z` puts the base parallel to XY in world coordinates; the reply reports the base side and notes how to turn the assembly for other sides. Nothing picked is moved or rotated. |
| D4 | Fit choices | All four: `auto` (default), `form` (tight), `silhouette`, `split`. |
| D5 | Auto order and split | `auto` steps **tight then silhouette, escalating to split when the silhouette is too loose**: one-piece form-fit pocket when the silicone drops straight in along the pour side; otherwise one-piece silhouette; if the silhouette's narrowest slice fills less than 90% of its outline, `auto` splits into two form-fit halves along X/Y/Z at the most balanced flat plane that releases with the clearance (or falls back to silhouette when the shell is too short for split pads or no axis has such a plane). `form` refuses a lock before edits; `split` forces two halves along `split_pull` (`auto` searches X, Y and Z, else refuses early). |
| D6 | Open top, ports | The shell never places or cuts pour holes or vents. Open-top silicones have none; the cradle's rim is open at the pour side, so a closed-top silicone's pour side stays exposed. No cutouts are made in the shell. |
| D7 | Defaults and ribs | 3 mm wall, 0.3 mm clearance, 3 mm base, 4 mm foot flange, two opposing 8 mm finger notches on, 20 ring slabs standard (32 high). External reinforcing ribs for heavy molds: `ribs: auto` (volume over 150 ml or a span over 120 mm), `on`, `off`. Open windows stay a follow-up. |
| D8 | Printer bed | No bed inputs, checks or bed-driven splitting. The reply reports each piece's bounding box, base side and orientation. |
| D9 | Delivery | One PR, phases as commits: tight one-piece, silhouette, split, polish/docs/tests. |

## Inputs (`support-shell`)

| Field | Default | Range / choices | Meaning |
|---|---|---|---|
| `body` | design's only body | one closed body | The finished silicone body, e.g. `Silicone` from `silicone-mold`. |
| `inserts` | none | up to 8 closed bodies | Rigid pieces that stay attached to the silicone; fitted with it as one assembly, untouched. |
| `pour_from` | `+Z` | `-X`, `+X`, `-Y`, `+Y`, `-Z`, `+Z` | Side the pour opening faces; local up axis. |
| `fit` | `auto` | `auto`, `form`, `silhouette`, `split` | Pocket fit (D4/D5). |
| `outline_density` | `standard` | `standard` (20), `high` (32) | Ring slabs along the pour axis. |
| `clearance` | `0.3` | 0.1 to 1.0 mm | Gap between silicone/inserts and pocket. |
| `shell_wall` | `3` | 2 to 6 mm | Cradle wall thickness. |
| `base_thickness` | `3` | 2 to 6 mm | Floor under the assembly. |
| `foot_margin` | `4` | 0 to 20 mm | Extra all-round width of the flat foot flange. |
| `finger_notches` | `true` | on / off | Two opposing 8 mm round bites in the rim. |
| `ribs` | `auto` | `auto`, `on`, `off` | External vertical stiffening gussets. |
| `split_pull` | `auto` | `auto`, `X`, `Y`, `Z` | With `fit: split`: direction the halves pull apart. |
| `keys` | `true` | on / off | Square + round registration keys across the split seam. |
| `key_diameter`, `key_clearance` | `5`, `0.2` | mm | Key size and socket clearance. |
| `bolt_ears` | `true` | on / off | External pads across the seam with bolt holes. |
| `bolt_diameter` | `4.5` | 2 to 10 mm | Bolt hole clearance diameter. |

## How it is built

**Solid shape from the mesh (holes filled).** The silicone and any attached inserts are merged as
one triangle mesh. A column grid through it records where material runs along the pour axis; each
horizontal slice fills its interior holes, so a hollow silicone is read as its solid outer shape
(never as an undercut or a loose slice). From that grid:

- **Tight rim**: the highest level at which a one-piece form-fit pocket still accepts the
  assembly straight from the pour side (every lower slice fits inside every slice above it). The
  rim can stop below the pour side when the shape rounds or narrows inward above (a rounded
  block stops about 4 mm below its top); the top stays open there. `form` refuses when the rim
  would be less than 25% of the height.
- **Silhouette looseness**: `min filled slice area / silhouette area`; below 90% is "too loose"
  and `auto` escalates to split. A pawn is 13%, a smoothed sweep corner 84%, a raw sweep corner
  outline 9%; a block outline/prism is 100% and stays a one-piece silhouette.
- **Split release**: a finer filled-voxel solid hull (same outer shape, holes closed) is cut into
  slices along each local axis; a flat split plane works when every occupied cell in every slice
  stays within the plane slice grown by the pocket clearance plus that cell's half-diagonal
  (grid rounding never rejects a shape that fits). Candidate planes cover 8-92% of each axis; the
  most balanced passing plane wins, and a horizontal plane also has to leave room for the key and
  bolt pads. Off-centre planes are therefore chosen when they are what lets a tapered or rounded
  shape release: a pawn splits along Z at 21% near its base, a smoothed sweep corner splits along
  Z at 61%, and a raw sweep corner outline/smooth silicone splits along Z at 15% near its base.
  A silicone with no such plane along X, Y or Z (for example the thin hand-built `Body6 (1)`) is
  refused or falls back to silhouette.

**Building.** The shell is built from stacked ring slabs (the outline builder): per height band,
a sketch with the outer loop grown by `clearance + wall` and the inner pocket loop grown by
`clearance`, extruded and joined onto the flat floor/foot slab, then history removed. Inner
growth carries about 1.8 grid cells of safety padding so stepping and tracing can never make the
pocket smaller than the silicone; minimum gap is exactly `clearance` at the floor and at least
`clearance` on the walls, measured with `inspect.clearance`. Silhouette uses the same shadow
outline grown three ways as straight-walled prisms (foot plate, wall ring, pocket). Ribs are
outside gusset boxes joined to the outer wall; notches are two cylinders through opposite rim
walls; split adds external key/bolt pads across the chosen plane before `solid.split_body` (the
plane comes from the release check, so it can sit off-centre), then `features::keys` (square +
round key with clearance) and bolt clearance holes through both halves, named `Support shell A`
/ `B` with their pull directions. The reply gives `split_plane` (origin and normal) with the
pull axis.

**Finding from prototyping: no exact-offset generator.** Cutting an outer block with SolidCraft's
offset of the hollow silicone body leaves the cavity core inside the pocket (or a connecting
bridge through the pour hole), and offsetting a smooth lofted outer envelope was refused as
non-manifold after a long attempt. The single stacked-ring builder works on every body,
including silicones made by both the offset and stacked-outline layers of `silicone-mold`, so
`shell_method` is not an input; `outline_density` selects 20 or 32 rings.

**Ribs.** `auto` adds them for assemblies over 150 ml or with a span over 120 mm; `on`/`off`
override. Gussets are 2.5 mm thick, project from the outer wall, run from near the foot to the
rim, stay outside the pocket and clear of the pad seams.

**Removal and reply.** Finger notches default on. Reply: `summary`, `body`, `inserts`, `fit`,
`shell_method: "outline"`, `pour_from`, `base_side`, dimensions, `ribs` mode/count,
`finger_notches`, `split_pull`, `split_plane` (origin and normal when split), `pieces` (name,
volume, bbox, pull when split), `filament` (ml and grams at PLA 1.24 g/cm3, solid, noting infill
uses less), notes and `host_calls`. The run selects and fits what it made with `host::reveal`. No
printer-bed check (D8).

## Checks and validation

Unit tests (85 total on merged `main` + this PR, 7 in `support_shell::tests`): drop-in box,
wide-base lock, filled hollow cavity, ring slabs, ribs auto thresholds, box split at the centre,
and off-centre split pads / plane-at-the-end refusal.

Plugin cases (17 in `tests/support-shell-*.json` on ten cleaned silicone fixtures):

| Case | What it checks |
|---|---|
| `support-shell-block-open` | tight one-piece, 0.3 mm, 3 mm wall, no ribs, 2 notches, volume/host calls |
| `support-shell-block-open-ribs` | `ribs: on`, `foot_margin: 0`, 6 ribs, volume |
| `support-shell-block-open-silhouette` | explicit silhouette, trim prism, volume |
| `support-shell-block-open-pour-x` | `pour_from: +X`, base side `-X`, orientation note, volume |
| `support-shell-block-insert` | silicone + attached `Support insert 1` fitted together, both untouched |
| `support-shell-block-closed-silhouette` | closed-top silicone, open top, volume |
| `support-shell-block-closed-split-z` | horizontal split along Z, two halves with keys/bolts, pulls/pads/holes, `split_plane` |
| `support-shell-pawn-auto` | auto escalates to split along X (silhouette only 13% full), halves and pulls |
| `support-shell-pawn-silhouette` | explicit silhouette one-piece on a locking shape |
| `support-shell-pawn-form-refused` | `form` refuses the lock before editing with the fix |
| `support-shell-pawn-split-z` | horizontal split along Z near the base (21% along Z), halves and pulls |
| `support-shell-sweep-loft` | smoothed/lofted sweep-corner silicone splits along Z at 50% (regression: old check refused it) |
| `support-shell-raw-sweep` | auto escalates on the stacked-outline raw sweep corner body to split along Z at 15% near the base (regression: old check refused all axes) |
| `support-shell-tilted-split-refused` | a tilted box with no flat X/Y/Z plane within clearance is refused early |
| `support-shell-cup-silhouette` | cup/hollow part |
| `support-shell-tube-silhouette` | tube with doors fixture (standalone silicone) |
| `support-shell-block-outline` | silicone made by the stacked-outline layer (258 faces) |

`tools/support_shell_check.py` runs the suite into saved designs and checks geometry beyond
the JSON expectations: inputs keep volume and bbox, shell pieces closed, full
`inspect.interference {}` clean (only the fixture's pre-existing silicone/insert peg overlap is
allowed), `inspect.clearance` pairs with each shell piece have no overlap and at least 0.3 mm
gap, floor on the expected base plane, split halves do not overlap, and points above the closed
top are outside the shell. All 15 checked cases pass.

### Retest after the split rewrite

A separate matrix ran `support-shell` with both `fit: auto` and `fit: split` against 24 silicone
bodies across the layer methods of `silicone-mold` and the hand-built body in `Dust+Corner.sc`:

- **prism**: block, cone, cup (two fixtures), ring block, raw sweep corner
- **exact offset**: block, cup, tube, pawn
- **stepped outline**: block, block outline (258 faces), cone, wedge, sweep corner, raw sweep corner, lid
- **smoothed / loft**: block, cone, wedge, sweep corner, two legs, raw sweep corner
- **hand-built from `Dust+Corner.sc`**: `Silicone` (1101 faces), `Body6 (1)` (thin 3.8 ml body)

Results after the rewrite: every `fit: split` request succeeded except `Body6 (1)`, which has no
flat X/Y/Z plane within the 0.3 mm clearance (it refuses early and auto stays on the one-piece
silhouette). The previously refused smoothed and tapered bodies now split:

| body | method | split plane from the reply |
|---|---|---|
| sweep corner (loft/smoothed) | smoothed | Z at 50% |
| sweep corner (steps) | stepped | Z near the base (auto chose tight instead) |
| wedge (smooth) | smoothed | Z at 61% |
| wedge (steps) | stepped | Z near the base |
| raw sweep corner outline/smooth | stepped/smoothed | Z at 15% near the base (auto escalates to split) |
| raw sweep corner prism | prism | Z near the base (auto tight) |
| `Dust+Corner.sc` `Silicone` | hand-built | Z at 15% near the base (auto escalates to split) |
| cone smooth | smoothed | X near the centre (auto escalates to split) |
| two-legs fallback | smoothed | Y near the centre (auto escalates to split) |
| pawn | offset | X near the centre (auto escalates); explicit Z splits at 21% near the base |

Auto results: tight one-piece for the prism/offset/tight-fitting bodies, cone (prism/steps),
sweep corner steps, ringblock, lid and block outline; one-piece silhouette for block steps and
block smooth (their narrowest slices fill 90.2-90.4% of the outline) and `Body6 (1)`; split for
the smoothed/tapered bodies above and any body whose silhouette fill is below 90%.

Commands run before committing (SolidCraft CLI 0.69.1, host minimum 0.68.0):
`cargo test`, `scripts\build.ps1`, `solidcraft-cli plugin check dist/solidcraft-mold`,
`python tools/dialog_check.py plugin.json`,
`solidcraft-cli plugin test dist/solidcraft-mold --require-cases` and
`python tools/support_shell_check.py`.

## Changes from the pre-implementation draft

- `shell_method` input removed: one ring-slab builder is used for all fits (see finding above).
- Tight pockets stop at the highest drop-in rim, which can be below the pour side; the reply
  notes how far, and the top is always open there.
- `auto` escalates from silhouette to split when the silhouette fill share is below 90% (the
  walkthrough's "if it was too loose then split escalates"; raised from 65% after retesting
  smoothed and stepped test models).
- Split release was rebuilt after the retest: the old trapped-gap column test refused smoothed
  and tapered bodies it should accept (a smoothed sweep corner, a smoothed wedge, a raw sweep
  corner outline/smooth body, the Dust+Corner `Silicone`). It now checks clearance-aware slice
  containment on the solid outer hull, searches planes along each axis (including off-centre
  ones) and reports `split_plane`.
- `outline_density` keeps standard 20 / high 32 ring slabs.

## Follow-ups

- `support_shell: true` on `silicone-mold` calling the same code.
- Open windows for filament saving and flexing.
- Printer-bed fit checks and automatic bed-driven splitting (wishlist, not this issue).
- Shells that stay on while mother-mold pieces or removed loose inserts are used.
- More than two pieces or side doors for an assembly locking along all three axes.
- A layout option that moves/rotates finished shell pieces for printing.
