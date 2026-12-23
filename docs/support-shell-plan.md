# Issue #29: support shell for a finished silicone mold — plan

Status: **plan agreed (D1-D9); no implementation yet.** Claimed by @usulrasolas.
Base: `main` at `f48209d` (MoldCraft 0.8.1, SolidCraft 0.68.0 minimum).
Related: #2 (silicone mold), #20 (split `silicone_mold.rs`), open drafts #28 and #34.

## Goal

A rigid cradle for a cured silicone mold made by `silicone-mold` (or another silicone copy),
so the silicone can be used on its own once the mother mold comes off: it sits level on the
bench with its pour side up and the pour opening clear, supports the sides and base, does not
bond to or intersect the silicone, and lets the silicone go in and come out without force.

Scope guard: the run only creates shell bodies. The picked silicone, any picked attached
inserts, and anything else in the design keep their geometry, placement and volume, checked
before and after. Shell bodies are named `Support shell`, or `Support shell A` and
`Support shell B` when split. No new host commands or permissions are expected; every run stays
inside the 256-call budget and refuses before editing if it cannot.

## Decisions (agreed)

| # | Decision | Agreed choice |
|---|---|---|
| D1 | Entry point | New separate `support-shell` entry reading a finished silicone body (option B). Reusable for spare silicones, leaves `silicone-mold`'s 256-call run untouched. |
| D2 | What it fits | Standalone cured silicone **plus optional attached inserts**. `inserts` picks rigid pieces that stay with the silicone (backing/plate inserts with pegs, loose inserts kept on it); shell fits the picked bodies as one assembly. Mother mold halves, doors, lid and inserts removed before casting stay out. |
| D3 | Pour sides | All six world sides, like `silicone-mold`. Built in a local frame around the silicone in place: floor opposite `pour_from`, rim at the silicone's high point on the pour side, notches at that rim. Only `+Z` puts the base parallel to the XY plane in world coordinates; the reply states the base plane and print orientation. The silicone and inserts are never moved or rotated. |
| D4 | Fit choices | `fit` offers all four: `auto` (default), `form`, `silhouette`, `split`. |
| D5 | Auto order and split | `auto` steps **tight then silhouette**: one-piece form-fit ("tight") when the silicone drops straight in along the pour side; otherwise one-piece silhouette with a note that `fit: split` gives full form-fit. `form` forces tight (refuses a lock before edits, naming `silhouette` and `split`). `silhouette` forces one-piece silhouette. `split` makes the two-piece form-fit clamshell: plane square to `split_pull` (`auto` tries X/Y/Z and picks one with no silicone undercut, else refuses early), keyed and bolted along the seam. `auto` never creates two pieces unasked; split is the next step chosen when silhouette is too loose. |
| D6 | Open top, ports | The shell never places or cuts pour holes or vents. Open-top silicones have none. A closed-top silicone's existing pour hole and vents sit on its pour side, and the cradle's rim is open at that side, so they stay exposed with no cutouts in the shell. |
| D7 | Defaults and ribs | 3 mm wall, 0.3 mm clearance, 3 mm base, 4 mm foot flange, two opposing 8 mm finger notches on, stacked outline standard (20 slabs). External reinforcing ribs are in scope for heavy molds: `ribs: auto` (default), `on`, `off`. Open windows stay a follow-up. |
| D8 | Printer bed | No printer-bed inputs, checks or bed-driven splitting in this work. The reply still reports each piece's bounding box and print orientation; bed fitting is a later wishlist item. |
| D9 | Delivery | One PR in four phases as commits: (1) tight one-piece cradle (`offset`/`outline`), (2) silhouette one-piece, (3) split two-piece keyed shell, (4) polish, docs and tests. Start coding after sign-off. |

## Inputs (`support-shell`)

| Field | Default | Range / choices | Meaning |
|---|---|---|---|
| `body` | design's only body | one closed body | The finished silicone body, e.g. `Silicone` from `silicone-mold`. |
| `inserts` | none | zero or more closed bodies | Rigid pieces that stay attached to the silicone. Fitted with it as one assembly and left untouched. |
| `pour_from` | `+Z` | `-X`, `+X`, `-Y`, `+Y`, `-Z`, `+Z` | Side of the silicone the pour opening faces; sets the local up axis (D3). |
| `fit` | `auto` | `auto`, `form`, `silhouette`, `split` | Pocket fit (D4/D5). |
| `shell_method` | `auto` | `auto`, `offset`, `outline` | How the pocket follows the assembly (see below). |
| `outline_density` | `standard` | `standard` (20 slabs), `high` (32) | Only for `outline`. |
| `clearance` | `0.3` | 0.1 to 1.0 mm | Uniform gap between silicone/inserts and pocket. |
| `shell_wall` | `3` | 2 to 6 mm | Cradle wall thickness. |
| `base_thickness` | `3` | 2 to 6 mm | Floor under the assembly. |
| `foot_margin` | `4` | 0 to 20 mm | Extra all-round width of the flat foot flange; 0 = no flange. |
| `finger_notches` | `true` | on / off | Two opposing round bites (8 mm) in the rim to lift the silicone. |
| `ribs` | `auto` | `auto`, `on`, `off` | External stiffening gussets; `auto` adds them for heavy assemblies. |
| `split_pull` | `auto` | `auto`, `X`, `Y`, `Z` | With `fit: split`: direction the halves come apart. |
| `keys` | `true` | on / off | Registration keys across the split seam, in seat pads/flanges thick enough for them. |
| `key_diameter`, `key_clearance` | `5`, `0.2` | mm | Key size and print clearance; `plan::check_wall`/the seam pads size them. |
| bolt flanges/ears | phase 3 | params to settle | Bolt ears across the split seam, sized before phase 3 starts. |

## Shape and construction

**Local frame and open top (any pour side).** In the `pour_from` frame, the cradle floor sits
`clearance + base_thickness` below the assembly's lowest point; the walls rise to its highest
point toward the pour side and stop level with it. The top is open at the pour side for every
`pour_from`: closed-top pour holes and vents on that side stay exposed (D6). The base is a flat
slab with an optional wider foot flange (`foot_margin`) on the same bottom plane. With `+Z`
the base is on the XY bench; with `±X`/`±Y` the same geometry stands on a vertical world plane
and the reply reports its orientation.

**Assembly.** When `inserts` are picked, the cavity tool is the silicone plus those bodies:
`offset` cuts the outer block with all of them at `clearance`; `outline`, drop-in, silhouette
and split checks run on the combined triangle mesh. None of the picked bodies is modified.

**Form-fit ("tight") pocket.** `fit: form`, or `auto` when it fits: the pocket follows the real
outer surface of the assembly grown by `clearance`. A one-piece pocket can only take an
assembly that drops straight in from the top: in horizontal slices along the pour axis, each
lower slice must fit inside every slice above it (the shape stays straight or widens toward the
pour side; it never shrinks upward). A box or an upward-widening taper passes; a pawn does not.
The check runs on the mesh before any edit; `form` refuses a locked shape early and names
`silhouette` and `split`.

**Silhouette fallback.** `fit: silhouette`, or `auto` for a locked shape: one-piece
straight-walled cradle from the largest horizontal outline of the whole assembly (the union of
all its slices across the height, not the bounding box), grown by `clearance`, with the same
flat floor and foot. It always drops in and lifts out straight; it holds the widest outline
and leaves space around narrower parts, which the reply notes. `auto` stays one piece here.

**Two-piece split (phase 3).** `fit: split` builds the full form-fit shell and cuts it on a
plane square to `split_pull`: X/Y split vertically, Z horizontally. Each half must release
along its pull direction; the assembly mesh is checked for undercuts along X, Y and Z before
any edit, and `auto` takes a clear axis. If all three lock, the run refuses early with the
reason (more than two pieces or side doors is a later feature). Half names are
`Support shell A` / `Support shell B` with their pull directions; keys and bolt flanges/ears
are added along the seam.

**Shell method.** The same two families as `silicone-mold`, applied to the picked assembly:

- `offset`: exact SolidCraft offset. Make the outer block (plus foot and ribs), cut it with the
  assembly at offset `clearance` (`keep_tools`, so nothing picked is touched), cut notches.
  Cheap and smooth. Because a refused host call ends the run on 0.68.0, `auto` sends only
  simple offset-safe bodies here, using the face-count guard from the silicone mold/#34 work
  (about 100 faces) plus any simpler shape test we can prove up front.
- `outline`: stacked ring slabs grown from the combined mesh with the existing `outline.rs`
  machinery: each slab is a ring between the outline grown by `clearance` (inner pocket) and
  `clearance + shell_wall` (outer wall), joined bottom to top, with the foot slab and floor.
  Works for any solid, including one made by the stacked-outline or prism layer. The inner
  pocket adds a one-cell safety pad to `clearance` so gridding never makes the pocket smaller
  than the assembly; the exact gap is measured with `inspect.clearance` and reported (roughly
  `clearance` to `clearance` + one cell for the outline path). The call estimate includes
  reads, slabs, joins, ribs, notches, split/keys and reveal; if it exceeds 256 the run refuses
  before editing with the fix (lower density, fewer pieces, or the offset method).

**Ribs.** With `ribs: auto`, external vertical gussets are added when the assembly is heavy
(e.g. volume over about 150 ml or footprint span over about 120 mm; thresholds tuned in
tests), otherwise `on`/`off` decides. They are about 2.5 mm thick, project about one wall
thickness outward, run from the foot to the rim on clear outer spans, stay out of the pocket
and clear of notches, keys and the split seam, and are counted in host calls.

**Removal.** Finger notches default on: two opposing 8 mm round cuts through the rim into the
pocket at clear wall spans. The reply reports clearance and the lift-out direction.

**Output.** One-piece: `Support shell`. Split: `Support shell A` and `Support shell B`, each
reported with its pull direction. Reply: a `summary` sentence, shell pieces with volume and
bounding box, method, clearance, wall, base, foot, ribs, notches, orientation/base plane,
approximate filament use (volume in ml and grams at PLA density 1.24 g/cm3, solid, noting
infill uses less), print orientation/access notes, and `host_calls`. No printer-bed check
(D8). The run selects and fits what it made with `host::reveal`.

## Checks the result must pass

Numbers and checks to be encoded as unit tests and `tests/support-shell-*.json` cases
(fixtures saved from `silicone-mold` runs, on 0.68.0):

- `inspect.interference` between shell and every existing body (silicone, inserts): empty,
  zero overlap.
- Minimum gap equals `clearance` for `offset` (0.3 mm) and stays between `clearance` and
  `clearance + outline cell` for `outline`, measured by `inspect.clearance` around both
  silicone and any inserts.
- Every shell piece is one closed solid; a box case's volume is checked against a hand
  derivation (outer block plus foot, less pocket, less notches, ribs if any).
- Silicone and picked inserts keep the same volume and bounding box before and after; only
  shell bodies are added; inputs are not renamed, moved, hidden or coloured.
- Flat bottom: every piece has a planar bottom on its base plane, walls rise without print
  overhangs; reply reports piece bounding boxes and orientation, with no bed check.
- Ports: open-top silicones have no pour hole or vents and none are added; a closed-top
  silicone's existing pour hole and vents remain open to the outside (column of test points
  above/along each port is outside shell material) for `+Z` and a non-`+Z` pour side.
- Fit rules: box passes tight in `auto`; pawn locks and gets one-piece silhouette in `auto`
  (reply says it is loose at the neck) with no split bodies created; `fit: form` refuses pawn
  before edits naming the fixes; `fit: silhouette` works for box and pawn; `fit: split` gives
  two keyed halves (phase 3) and refuses an all-locked shape early.
- Inserts: a silicone with an attached backing insert (picked in `inserts`) gets a shell fitted
  around the pair; both bodies unchanged, clearance around both, no interference.
- Ribs: a heavy assembly with `ribs: auto` has external ribs outside the pocket with no
  interference; light assembly has none; `on`/`off` override.
- Non-`+Z` pour side: at least one case (e.g. `pour_from: +X`) places floor/rim/notches/ports
  in the right local orientation around the silicone without moving it.
- Budget: reported `host_calls` at most 256; an over-budget outline request refuses before any
  edit with the fix.
- Test parts: open-top box (offset), pawn (locking), cup/hollow part, closed-top with pour
  hole/vents, tube with doors (standalone silicone), one stacked-outline/complex silicone,
  attached-insert silicone, a non-`+Z` pour side, a heavy/ribs case, and a split-keyed case
  once phase 3 lands.

Commands before committing, per `AGENTS.md`: `cargo test`, `scripts\\build.ps1` (or
`scripts/build.sh`), `solidcraft-cli plugin check dist/solidcraft-mold`,
`python tools/dialog_check.py plugin.json`, and
`solidcraft-cli plugin test dist/solidcraft-mold --require-cases` on SolidCraft 0.68.0.

## Phases (one PR, commits in this order)

1. **Tight one-piece cradle:** entry, validation, `offset` and `outline` form-fit pocket,
   drop-in check, foot, notches, ribs, reply and tests.
2. **Silhouette one-piece:** locked-shape detection, silhouette cradle, `fit: silhouette` and
   `auto` fallback, tests.
3. **Split two-piece:** `fit: split`, undercut-free axis choice, keys, bolt flanges/ears, tests.
4. **Polish:** README/AGENTS/icon, schema/version bump alongside `solidcraft-workshop.json`,
   overview/help text, remove or fold this plan doc.

## Out of scope / later wishlist

- `support_shell: true` on `silicone-mold` calling the same code (option A).
- Open windows for filament saving and flexing.
- Printer-bed inputs, fit checks, or automatic splitting of oversized shells (D8; later).
- Shells that stay on while the mother mold, doors, lid or removed loose inserts are used.
- More than two pieces or side doors for an assembly that locks along all three pull axes.
- A layout option that moves/rotates finished shell pieces for printing (the shell stays in
  place around the silicone; orientation is reported).

## Files

- New `src/support_shell.rs` (entry, validation, construction), pure helpers kept
  unit-testable; reuse `mesh`, `survey`, `outline`, `ports`/`features` and `host` instead of
  duplicating them.
- `plugin.json`: new `support-shell` entry, fields, `runtime.commands` (expected unchanged),
  version bump alongside `solidcraft-workshop.json`; new ribbon icon
  `assets/icons/support-shell.svg` if it gets a ribbon slot; README section and `AGENTS.md`
  note; tests and fixtures; this plan doc removed or folded into README when work is ready.
- Keep `silicone_mold.rs` untouched except shared helpers if strictly needed (issue #20 is
  splitting that file separately), and rebase on `main` if #28/#34 merge first.
