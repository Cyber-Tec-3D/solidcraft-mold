# Mold Maker

A SolidCraft plugin that makes a two-part casting mold around a part: pick the part, choose the
way the mold opens, and it builds a block around the part, cuts the part's shape out of it and
splits it into a top and a bottom half you can 3D print, then pour resin, plaster, wax or
silicone into.

![The two halves laid out for printing](docs/halves.png)

## What it makes

- **The cavity**: the part's shape, cut out of a block that has the **wall** thickness you
  choose on every side. With a **shrink allowance**, the cavity is that many percent bigger,
  so the casting comes out at size once it shrinks.
- **The parting plane**, where the mold splits, square to the direction it **opens along**
  (X, Y or Z):
  - *At the widest section* (the default) samples the part's cross-section along the opening
    direction and splits where it is widest across, so both halves pull off. A ball splits at its
    equator; a part with a flat base (a cone standing up) splits at the base itself, which gives
    an open-faced cavity in one half and a flat lid for the other.
  - *Halfway up the part*, or *at a height I give* above the part's base.
- **Registration keys**: round bumps on the bottom half and matching sockets in the top, with a
  clearance so printed halves still close. There are three, on three sides, so the halves go
  together one way only.
- **A pour spout** with a funnel, through the top half down to the part's highest point, and
  **air vents** up from the part's other high points, where air would otherwise be trapped.
- **Clamp bolt holes** through both halves at the corners (3.4 mm for M3 bolts by default).
- **Undercut warning**: if a piece of the part would lock into a half (a bump below the parting
  plane that sticks out sideways, say), the result says which half and roughly where. Cast that
  part in something flexible, try another opening direction or parting plane, or split the part.

The halves are named `Mold top` and `Mold bottom` and coloured blue and orange. The part stays in
the design, hidden. **Lay out for printing** turns the top half over and sets it beside the
bottom one, both with the parting face up. Everything is ordinary SolidCraft bodies, made in one
undo step.

## Use it

Install the latest release from **Preferences › Plugins › Install from URL…** with
`Cyber-Tec-3D/solidcraft-mold`, or install `solidcraft-mold.zip` with **Install plugin…**. Then
select the part and choose **Mold › Casting mold** on the ribbon (or **Plugins › Mold Maker**).
The dialog previews the mold as you change it.

From an agent or a script, the entry is `solidcraft-mold.casting-mold`; its fields are in
`plugin.json`.

## Limits of this version

- The parting surface is a flat plane. Parts that need a stepped or curved parting line (the
  SolidWorks Mold Tools style: parting line, shut-off surfaces, core and cavity) are planned next.
- The parting plane, spout and vents are found by sampling the part on a 16 by 16 by 24 grid, so
  very thin features can be missed. Check the spout reaches where you want to pour.
- No sprue runners, gates or overflow wells yet.

## Build and test

See [AGENTS.md](AGENTS.md).

## Licence

MIT or Apache-2.0, at your option.
