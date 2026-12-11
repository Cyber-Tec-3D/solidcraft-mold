# Mold Maker

A SolidCraft plugin that makes molds around a part. Pick the part and one of three tools on the
**Mold** ribbon tab:

- **Casting mold**: a two-part mold to 3D print and pour resin, plaster or wax into.
- **Injection mold**: an injection mold's core and cavity inserts, with a parting surface that
  follows the part's outline (the SolidWorks Mold Tools kind), sprue, runner, gate, ejector pins
  and cooling.
- **Silicone box**: a box to pour silicone around the part, with how much silicone to mix.

![The two halves of a casting mold laid out for printing](docs/halves.png)

Every tool previews as you change its settings, makes ordinary SolidCraft bodies in one undo
step, and never changes the part itself (it's copied, and hidden if you like).

## Casting mold

- **The cavity**: the part's shape, cut out of a block that has the **wall** thickness you
  choose on every side. With a **shrink allowance**, the cavity is that many percent bigger.
- **Several parts** in one mold: pick them all.
- **The parting plane**, square to the direction the mold **opens along** (X, Y or Z): where
  the part is *widest* (a ball splits at its equator, a part with a flat base at the base, for
  an open-faced mold), *halfway up*, *at a height*, or *at a face you pick*.
- **Pouring is by gravity**, from the top (Z), whichever way the mold opens: a **spout** with a
  funnel down to each part's highest point, or **one sprue and runners** along the parting plane
  to every part. **Air vents** go up from the other high points.
- **Registration keys** (bumps on the bottom half, sockets in the top, on three sides so the
  halves fit one way only) and **clamp bolt holes** at the corners.
- **Checks**: where the halves would lock on the casting (**undercuts**, with which half and
  where), and how much of the part has too little **draft**. *Show draft* colours the part.
- **Lay out for printing** turns the top half over beside the bottom one.

## Injection mold

- **Core and cavity inserts**: the cavity (A) insert, that the plastic comes in through, and
  the core (B) insert, that the part is pushed off.
- **The parting surface follows the part's outline**: the split runs round the part where it is
  widest seen along the opening direction, at each place's own height, then straight out to the
  insert's edge; inside the part it goes through the part's own material, and across a hole as a
  shut-off. **Split vertical walls** along their middle, or at their bottom edge (a lid open
  underneath: the line goes round the rim, not across its side) or top edge. Or choose a flat
  parting, as the casting mold's.
- **The feed**: an **edge gate** (a tapered sprue down beside the part, a cold-slug well, a round
  runner on the parting surface and a thin gate into the part's -u side), or a **direct sprue**
  into the part's top.
- **Ejector pin holes** up through the core to the part's underside, spread out, where there is
  part all round the pin.
- **Cooling channels**: straight holes across each insert, above and below the part.
- **Shrink allowance** (0.5% by default: ABS, PC, PLA; about 1.5-2% for PP and PE),
  **alignment keys** and **bolt holes**.
- **Checks**, read off the inserts as made: undercuts (where a side action or lifter would be
  needed) and draft.

The curved split is built from 36 sections round the part, so its inserts are kept as plain
solids (their history removed); the part's own history stays.

## Silicone box

- The part stands **on the floor** (an open-faced mold: its base is where you pour later), or
  **up on a stalk**, so the silicone goes all round (cut it open; the stalk's hole is the pour
  hole).
- **Silicone thickness** round and over the part, the box's wall and floor, and **split in
  two** so the box comes off the cured silicone.
- The result says how much silicone to mix, in ml and grams.

## Use it

Install the latest release from **Preferences › Plugins › Install from URL…** with
`Cyber-Tec-3D/solidcraft-mold` (SolidCraft then offers updates), or install
`solidcraft-mold.zip` with **Install plugin…**. Select the part and choose a tool on the **Mold**
tab (or **Plugins › Mold Maker**).

From an agent or a script, the entries are `solidcraft-mold.casting-mold`,
`solidcraft-mold.injection-mold` and `solidcraft-mold.silicone-box`; their fields are in
`plugin.json`.

## Limits

- The injection mold takes one part (one cavity). The edge gate goes in on the part's -u side.
- The curved parting is found on 36 rays round the part: very spiky outlines are followed
  roughly. Check the undercut report.
- The analysis reads the part's triangles at 0.05 mm (coarser for very detailed parts), so very
  thin features can be missed.
- Side actions, lifters and mold bases aren't made, only reported where needed.

## Build and test

See [AGENTS.md](AGENTS.md).

## Licence

MIT or Apache-2.0, at your option.
