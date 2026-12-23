# Issue #29: support shell for a finished silicone mold — draft plan

Status: **draft for alignment; no implementation yet.** Claimed by @usulrasolas.
Base: `main` at `f48209d` (MoldCraft 0.8.1, SolidCraft 0.68.0 minimum).
Related: #2 (silicone mold), #20 (split `silicone_mold.rs`), open drafts #28 and #34.

## Goal

A rigid cradle for a cured silicone mold made by `silicone-mold` (or another silicone copy),
so the silicone can be used on its own once the mother mold comes off: it sits level on the
bench with its pour side up and the pour opening clear, supports the sides and base, does not
bond to or intersect the silicone, and lets the silicone go in and come out without force.

Scope guard: the run only creates shell bodies. The picked silicone (and the part, or anything
else in the design) keeps its geometry, placement and volume, checked before and after. Shell
bodies are named `Support shell`, or `Support shell A` and `Support shell B` when split. No new
host commands or permissions are expected; every run stays inside the 256-call budget and
refuses before editing if it cannot.

## Decisions to confirm

These are the choices that shape the tool. My recommendation is first in each row.

| # | Decision | Recommendation | Other way |
|---|---|---|---|
| D1 | How it is called | New separate `support-shell` entry that reads a finished silicone body (option B). Reusable for spare silicones and keeps `silicone-mold`'s 256-call run untouched. | Option A: `support_shell: true` on `silicone-mold`, or add that later calling the same code. |
| D2 | What it fits | Standalone cured silicone body only. The mother mold (halves, doors, inserts, lid) is off and not part of the shell; a backing/loose insert still attached to the silicone is out of the first cut. | Fit with the mother mold still on, or include attached inserts as extra picked bodies. |
| D3 | Pour side | World `+Z` up for the first cut. `pour_from` names the side; any other side is refused before edits with the fix to rotate the silicone so its pour side faces `+Z`. | Build for other world sides in the same cut (extra orientation handling). |
| D4 | Locking shapes (pawn) | `fit: auto`: form-fit pocket when the silicone drops straight in and out; otherwise a one-piece `silhouette` cradle (straight walls from the largest outline, so it still lifts out freely and holds the base/level). `split: true` asks for a two-piece form-fit shell instead. | Make `split: true` the automatic choice for locking shapes, or refuse until split exists. |
| D5 | Two-piece split (phase 2) | Two form-fit halves split on a plane square to a pull axis; `split_pull: auto` picks an axis with no undercut on the silicone (X/Y/Z tried in turn), else refuses before edits. Join with external flanges/bolt ears along the seam plus a registration lip or keys (exact joint to settle before phase 2). | Keys only, or strap grooves only, or no split in this issue. |
| D6 | Closed-top, ports, access | The top stays fully open at the pour side (rim level with the silicone's highest point), so a closed-top silicone's pour hole and vents on `+Z` are open with no port cutouts. Doors, lid, loose inserts and secondary parting belong to the mother mold, which is off in standalone use, so no cutouts for them in v1. | Cut reliefs for ports/doors or support the shell alongside mother-mold pieces. |
| D7 | Defaults | 3 mm wall, 0.3 mm clearance, 3 mm base, 4 mm foot flange, two opposing 8 mm round finger notches on, stacked outline at standard (20 slabs), no windows/ribs yet. | Different numbers, notches off/smaller, or windows/ribs in the first cut. |
| D8 | Printer bed | Report each shell piece's bounding box and print orientation. No bed setting in MoldCraft today; an optional bed fit check/warning can be added, but splitting an oversized shell into keyed segments stays a follow-up unless needed now. | Add bed size inputs and automatic printable splitting in this issue. |
| D9 | Delivery | One PR, phases as separate commits: (1) one-piece `offset`/`outline` cradle, (2) split keyed shell, (3) polish, docs and any agreed extras. Start coding once D1-D8 are settled. | Split into a second PR after the one-piece cradle proves out. |

## Proposed inputs (`support-shell`)

| Field | Default | Range / choices | Meaning |
|---|---|---|---|
| `body` | only body in the design | picked closed body | The finished silicone body, e.g. `Silicone` from `silicone-mold`. |
| `pour_from` | `+Z` | `-X`, `+X`, `-Y`, `+Y`, `-Z`, `+Z` | Side of the silicone the pour opening faces. `+Z` is up on the XY bench (D3). |
| `fit` | `auto` | `auto`, `form`, `silhouette` | Pocket fit (D4). `form` refuses a locked silicone with the fix (`silhouette` or `split`). |
| `shell_method` | `auto` | `auto`, `offset`, `outline` | How the pocket follows the silicone (see below). |
| `outline_density` | `standard` | `standard` (20 slabs), `high` (32) | Only for `outline`. |
| `clearance` | `0.3` | 0.1 to 1.0 mm | Uniform gap between silicone and pocket. |
| `shell_wall` | `3` | 2 to 6 mm | Cradle wall thickness. |
| `base_thickness` | `3` | 2 to 6 mm | Floor under the silicone. |
| `foot_margin` | `4` | 0 to 20 mm | Extra all-round width of the flat foot flange; 0 = no flange. |
| `finger_notches` | `true` | on / off | Two opposing round bites (8 mm) in the rim to lift the silicone. |
| `split` | `false` | on / off | Two-piece keyed shell (phase 2, D5). |
| `split_pull` | `auto` | `auto`, `X`, `Y`, `Z` | With `split`: the direction the halves come apart; `auto` picks an axis with no silicone undercut. |
| `keys` | `true` | on / off | Registration keys across the split seam (same idea as the mold halves). |
| `key_diameter`, `key_clearance` | `5`, `0.2` | mm | Key size and print clearance. |

No `windows`/ribs field in the first cut (D7).

## Shape and construction

**Open top.** The cradle floor sits `clearance + base_thickness` below the silicone's lowest
point; the walls rise to the silicone's highest point along the pour side and stop level with
it. The top is open, so the pour opening, and a closed-top mold's pour hole and vents on `+Z`,
are never covered. The base is a flat slab with an optional wider foot flange (`foot_margin`)
on the same bottom plane; the shell stands flat with no supports.

**Form-fit pocket.** With `fit: form` (or `auto` when it fits), the pocket follows the real
silicone outer surface grown by `clearance`. A one-piece pocket can only take a silicone that
drops straight in from the top: in horizontal slices along the pour axis, each lower slice must
fit inside every slice above it (the shape may stay straight or widen upward, never shrink
upward). A box or a prism passes; a pawn does not. The check is done on the silicone mesh before
any edit. If a shape locks, `form` refuses early and names the two fixes.

**Silhouette fallback.** For a locked shape with `split: false`, `fit: auto` builds a one-piece
straight-walled cradle from the largest horizontal outline of the silicone across its height
(real mesh silhouette, not the bounding box), grown by `clearance`, with the same flat floor
and foot. The silicone always drops in and lifts out straight; it is held level and located at
its widest outline, with space left around narrower parts. The reply says where it is loose.

**Two-piece split (phase 2).** `split: true` makes a full form-fit shell and cuts it on a plane
square to the split pull. Each half must release along its pull direction; the silicone mesh
is checked for undercuts along `X`, `Y` and `Z` before any edit, and `auto` takes a clear axis.
If all three lock, the run refuses early with the reason (more than two pieces or side doors is
a later step). Registration keys and bolt ears/flanges go on the split seam.

**Shell method.** The same two families as `silicone-mold`, applied to the silicone body:

- `offset`: exact SolidCraft offset. Make the outer block (plus foot), cut it with the silicone
  at offset `clearance` (`keep_tools`, so the silicone is never touched), cut notches. This is
  the cheap, smooth path. Because a refused host call ends the run on 0.68.0, `auto` sends only
  simple offset-safe bodies here, using the face-count guard from the silicone mold/#34 work
  (about 100 faces) plus any simpler shape test we can prove up front.
- `outline`: stacked ring slabs grown from the silicone mesh with the existing `outline.rs`
  machinery: each slab is a ring between the outline grown by `clearance` (inner pocket) and
  `clearance + shell_wall` (outer wall), joined bottom to top, with the foot slab and floor.
  Works for any solid silicone, including one made by the stacked-outline or prism layer.
  The inner pocket adds a one-cell safety pad to `clearance` so gridding can never make the
  pocket smaller than the silicone; the exact gap is measured with `inspect.clearance` and
  reported (roughly `clearance` to `clearance` + one cell for the outline path). The call
  estimate includes reads, slabs, joins, notches, split/keys and reveal; if it exceeds 256 the
  run refuses before editing with the fix (lower density, fewer pieces, or the offset method).

**Removal.** Finger notches are two opposing round cuts (8 mm) through the rim into the pocket
at clear wall spans, default on. The reply reports clearance and the lift-out direction.

**Output.** One-piece: `Support shell`. Split: `Support shell A` and `Support shell B`, each
reported with its pull direction. Reply: a `summary` sentence, shell pieces with volume and
bounding box, method, clearance, wall, base, foot, notches, approximate filament use (volume in
ml and grams at PLA density 1.24 g/cm3, solid, with a note that infill uses less), print
orientation/notes, and `host_calls`. The run selects and fits what it made with `host::reveal`.

## Checks the result must pass

Numbers and checks to be encoded as unit tests and `tests/support-shell-*.json` cases
(fixtures saved from `silicone-mold` runs, on 0.68.0):

- `inspect.interference` between shell and silicone (and any other existing body): empty, zero
  overlap volume.
- Minimum gap silicone-to-shell equals `clearance` for `offset` (0.3 mm) and stays between
  `clearance` and `clearance + outline cell` for `outline`, measured by `inspect.clearance`.
- Every shell piece is one closed solid; a box case's volume is checked against a hand
  derivation (outer block plus foot, less pocket, less notches).
- The silicone's volume and bounding box are unchanged before and after; only the new shell
  bodies are added; the input body is not renamed, moved, hidden or coloured.
- Flat bottom: every shell piece has a planar bottom on the base plane (z-min constant over the
  bottom face), walls rise without overhangs for support-free printing; pieces fit the
  workspace/origin and report their bounding boxes.
- Pour opening open: for a closed-top silicone with pour hole and vents, a column of test
  points above each port is outside shell material; for open-top silicones the whole top is
  clear.
- Lock rules: box/prism passes the drop-in check; pawn fails it and gets the silhouette cradle
  in `auto` (or a two-piece split with `split: true` after phase 2); silicone unchanged.
- Budget: reported `host_calls` at most 256; an over-budget outline request is refused before
  any edit with the fix.
- Test parts: simple open-top box (offset), pawn (locking), cup/hollow part, closed-top mold
  with pour hole and vents, tube with doors (standalone silicone), one stacked-outline or
  complex-layer silicone; plus a split-keyed case when phase 2 lands.

Commands before committing, per `AGENTS.md`: `cargo test`, `scripts\\build.ps1` (or
`scripts/build.sh`), `solidcraft-cli plugin check dist/solidcraft-mold`,
`python tools/dialog_check.py plugin.json`, and
`solidcraft-cli plugin test dist/solidcraft-mold --require-cases` on SolidCraft 0.68.0.

## Follow-ups (unless D1-D8 move them into this issue)

- `support_shell: true` on `silicone-mold` calling the same code (option A).
- Open windows/ribs for filament saving and flexing.
- Automatic splitting of an oversized shell into printable keyed segments, or a bed-size check.
- Shells that stay on while the mother mold, doors, lid or attached inserts are used.
- More than two pieces or side doors for a silicone that locks along all three pull axes.
- Pour sides other than world `+Z` in the same run.

## Files

- New `src/support_shell.rs` (entry, validation, construction), pure helpers kept unit-testable;
  reuse `mesh`, `survey`, `outline`, `ports`/`features` and `host` instead of duplicating them.
- `plugin.json`: new `support-shell` entry, fields, `runtime.commands` (expected unchanged),
  version bump alongside `solidcraft-workshop.json`; new ribbon icon
  `assets/icons/support-shell.svg` if it gets a ribbon slot; README section and `AGENTS.md`
  note; tests and fixtures; this plan doc removed or folded into README when work is ready.
- Keep `silicone_mold.rs` untouched except shared helpers if strictly needed (issue #20 is
  splitting that file separately), and rebase on `main` if #28/#34 merge first.
