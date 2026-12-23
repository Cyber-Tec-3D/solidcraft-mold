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
| D5 | Auto order and split | `auto` steps **tight then silhouette, escalating to split when the silhouette is too loose**: one-piece form-fit pocket when the silicone drops straight in along the pour side; otherwise one-piece silhouette; if the silhouette's narrowest slice fills less than 65% of its outline, `auto` splits into two form-fit halves along an undercut-free X/Y/Z axis (or falls back to silhouette when the shell is too short for split pads or all three axes lock). `form` refuses a lock before edits; `split` forces two halves along `split_pull` (`auto` picks a clear axis, else refuses early). |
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
- **Silhouette looseness**: `min filled slice area / silhouette area`; below 65% is "too loose"
  and `auto` escalates to split. A pawn is 13%; a box with a slight waist stays above.
- **Split release**: filled column runs along each world axis checked at the mid plane for
  trapped gaps; `auto` tries the two axes across the pour direction first, then the pour axis.
  A pawn splits along X or Y; Z locks (trapped gap about 15 mm).

**Building.** The shell is built from stacked ring slabs (the outline builder): per height band,
a sketch with the outer loop grown by `clearance + wall` and the inner pocket loop grown by
`clearance`, extruded and joined onto the flat floor/foot slab, then history removed. Inner
growth carries about 1.8 grid cells of safety padding so stepping and tracing can never make the
pocket smaller than the silicone; minimum gap is exactly `clearance` at the floor and at least
`clearance` on the walls, measured with `inspect.clearance`. Silhouette uses the same shadow
outline grown three ways as straight-walled prisms (foot plate, wall ring, pocket). Ribs are
outside gusset boxes joined to the outer wall; notches are two cylinders through opposite rim
walls; split adds external key/bolt pads before `solid.split_body`, then `features::keys`
(square + round key with clearance) and bolt clearance holes through both halves, named
`Support shell A` / `B` with their pull directions.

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
`finger_notches`, `split_pull`, `pieces` (name, volume, bbox, pull when split), `filament`
(ml and grams at PLA 1.24 g/cm3, solid, noting infill uses less), notes and `host_calls`. The
run selects and fits what it made with `host::reveal`. No printer-bed check (D8).

## Checks and validation

Unit tests (59 total, 6 new in `support_shell::tests`): drop-in box, wide-base lock, filled
hollow cavity, ring slabs, ribs auto thresholds, split-axis release.

Plugin cases (14 new in `tests/support-shell-*.json` on the seven cleaned silicone fixtures):

| Case | What it checks |
|---|---|
| `support-shell-block-open` | tight one-piece, 0.3 mm, 3 mm wall, no ribs, 2 notches, volume/host calls |
| `support-shell-block-open-ribs` | `ribs: on`, `foot_margin: 0`, 6 ribs, volume |
| `support-shell-block-open-silhouette` | explicit silhouette, trim prism, volume |
| `support-shell-block-open-pour-x` | `pour_from: +X`, base side `-X`, orientation note, volume |
| `support-shell-block-insert` | silicone + attached `Support insert 1` fitted together, both untouched |
| `support-shell-block-closed-silhouette` | closed-top silicone, open top, volume |
| `support-shell-block-closed-split-z` | horizontal split along Z, two halves with keys/bolts, pulls/pads/holes |
| `support-shell-pawn-auto` | auto escalates to split along X (silhouette only 13% full), halves and pulls |
| `support-shell-pawn-silhouette` | explicit silhouette one-piece on a locking shape |
| `support-shell-pawn-form-refused` | `form` refuses the lock before editing with the fix |
| `support-shell-pawn-split-z-refused` | `split_pull: Z` refused early because the pawn locks along Z |
| `support-shell-cup-silhouette` | cup/hollow part |
| `support-shell-tube-silhouette` | tube with doors fixture (standalone silicone) |
| `support-shell-block-outline` | silicone made by the stacked-outline layer (258 faces) |

`tools/support_shell_check.py` runs the suite into saved designs and checks geometry beyond
the JSON expectations: inputs keep volume and bbox, shell pieces closed, full
`inspect.interference {}` clean (only the fixture's pre-existing silicone/insert peg overlap is
allowed), `inspect.clearance` pairs with each shell piece have no overlap and at least 0.3 mm
gap, floor on the expected base plane, split halves do not overlap, and points above the closed
top are outside the shell. All 12 checked cases pass.

Commands run before committing (SolidCraft CLI 0.69.1, host minimum 0.68.0):
`cargo test` (59 passed), `scripts\build.ps1`, `solidcraft-cli plugin check dist/solidcraft-mold`
(no problems), `python tools/dialog_check.py plugin.json` (0 problems),
`solidcraft-cli plugin test dist/solidcraft-mold --require-cases` and
`python tools/support_shell_check.py`.

## Changes from the pre-implementation draft

- `shell_method` input removed: one ring-slab builder is used for all fits (see finding above).
- Tight pockets stop at the highest drop-in rim, which can be below the pour side; the reply
  notes how far, and the top is always open there.
- `auto` escalates from silhouette to split when the silhouette fill share is below 65% (the
  walkthrough's "if it was too loose then split escalates").
- `outline_density` keeps standard 20 / high 32 ring slabs.

## Follow-ups

- `support_shell: true` on `silicone-mold` calling the same code.
- Open windows for filament saving and flexing.
- Printer-bed fit checks and automatic bed-driven splitting (wishlist, not this issue).
- Shells that stay on while mother-mold pieces or removed loose inserts are used.
- More than two pieces or side doors for an assembly locking along all three axes.
- A layout option that moves/rotates finished shell pieces for printing.
