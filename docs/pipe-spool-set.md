# Example: a complete sand casting set, the US Navy pipe spool

A short cast iron pipe with a flange at each end, with everything its sand mold is made of, in one
design.

**It is not ready to pour.** The sprue, runner, gates, risers and vents are missing. The set is for
learning the parts of a mold. It gives no melting or pouring instructions. Molten metal is dangerous.

![The mold opened: cope and drag side by side, with the core, the casting, both pattern halves and both halves of the core box beside them](pipe-spool-set.png)

**To open it:** download [pipe-spool-set.sc](../tests/pipe-spool-set.sc) (the *Download raw file*
button) and open it in SolidCraft. There the mold is closed, with the core inside: hide *Cope sand* and
*Cope flask* to look in. The picture shows the cope turned over and the core lifted out.

## The pieces

| Piece | What it is for | Volume |
|---|---|---|
| *Casting* | the part you want, at the drawing's size | 983.6 cm³ |
| *Drag pattern*, *Cope pattern* | the lower and upper half of the shape you ram the sand round | 1121.1 and 1136.1 cm³ |
| *Core* | the sand bar that makes the bore; its ends rest in the hollows that the pattern's ends (the core prints) leave | 980.8 cm³ |
| *Core box bottom*, *Core box top* | what you ram the core in | 759.2 and 743.7 cm³ |
| *Drag sand*, *Cope sand* | the sand in the lower and upper frame | 15103.2 and 15088.1 cm³ |
| *Drag flask*, *Cope flask* | the wooden frames that hold the sand, marked D and C | 3920.0 and 3920.1 cm³ |

The drag pattern is a little smaller than the cope pattern: one of its prints has a flat, and so has the
core, so the core goes in one way only.

## The order of work

1. Make the core: close the core box, ram it from its open end, and open it.
2. **Ram the drag.** Put the drag pattern on a flat board, flat side down, with the drag flask upside
   down round it. Ram the sand.
3. **Turn it over.**
4. **Ram the cope.** Set the cope pattern on the drag pattern and the cope flask on the drag, with C and
   D on the same side. Ram the sand.
5. **Draw the pattern.** Lift the cope off and take both pattern halves out of the sand.
6. **Set the core** in the drag, its flat in the hollow with the flat.
7. **Close** the cope onto the drag.

A real mold also needs its sprue, runner, gates, risers and vents before you close it.

## How it was made

The set uses the plugin's own tools, so you can make one for your own part the same way:

1. Draw the casting as it leaves the sand: bigger by the shrink allowance, with the extra metal for
   machining.
2. **Sand core** on its bore gives the core, the core box and the *Core seat*.
3. Draw the pattern: the same shape, solid, with draft. Join the core seat to it: that makes the prints.
4. **Sand frames** round the pattern, meeting *Halfway up the part*, gives the two flasks.
5. Fill each frame with a block of sand, cut the pattern out of it, and split the pattern at the parting.

## The numbers

Inches, as on the drawing.

| What | Amount | From |
|---|---|---|
| Flanges | 6 1/2 across, 13/16 thick | course, fig. 14-2 |
| Between the flanges | 5 | course, fig. 14-2 |
| Bore | 2 1/2 | course, fig. 14-2 |
| Pipe wall | 5/16 | course, fig. 14-2 |
| Fillets | 1/4 radius | course, fig. 14-2 |
| Extra for machining, flange faces and rims | 1/8 | course, fig. 14-2 D |
| Draft on both faces of each flange | 1/16 | course, fig. 14-2 D |
| Shrink allowance, gray iron | 1/8 per foot | manual, table 4 |
| Core print, past the draft | 2 1/2, the core's diameter | manual, table 3 |
| Core's clearance in its prints | 0.2 mm | our choice, Sand core's default |
| Sand round the pattern | at least 2 | our choice, Sand frames' default |
| Flasks | 16 1/4 x 11 inside, 1 x 6 boards | Sand frames |

- **Course:** US Navy training course *Patternmaker 3 & 2*, NAVTRA 10578-C (1973), figure 14-2, printed
  pages 368-369.
- **Manual:** US Navy *Foundry Manual*, NAVSHIPS 250-0334 (1958), tables 3 and 4. It says itself that
  there are no fixed rules for core prints.

The figures, pages and amounts are the ones recorded in
[#8](https://github.com/Cyber-Tec-3D/solidcraft-mold/issues/8#issuecomment-7933413837). The design is
modeled from the dimensions; no figure of either book is copied.

## Left out

- Sprue, runner, gates, risers and vents, the core's vent too.
- The course's crush strip, and its allowance for the cope overhanging the core prints.
- Draft on the ends of the core prints, and the pattern's dowels.

The casting is at the drawing's size. A real one comes out thicker at the flange faces and rims, by the
metal left for machining. **Nobody has cast this set yet.**

## Changing it

The numbers are in [make_pipe_spool_set.py](../tools/make_pipe_spool_set.py), which builds the set with
the plugin's tools and writes it as [a command script](../tools/parts/pipe-spool-set.json).
[check_pipe_spool_set.py](../tools/check_pipe_spool_set.py) builds it both ways and checks each volume
against one worked out by hand, that no two bodies overlap in the closed mold, and that the openings are
open.
