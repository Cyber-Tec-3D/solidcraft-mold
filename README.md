# Mold Maker

A SolidCraft plugin that makes molds around a part. Pick the part and one of three tools on the
**Mold** ribbon tab:

- **Casting mold**: a two-part mold to 3D print and pour resin, plaster or wax into.
- **Injection mold**: an injection mold's core and cavity inserts, with a parting surface that
  follows the part's outline (the SolidWorks Mold Tools kind), several cavities, side actions,
  sprue, runners, gates, ejector pins, cooling, a press frame, and the shot and clamp force.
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

![Four cavities of a lid, parted at their rims, fed from one sprue: the core insert seen from above](docs/four-cavities.png)

- **Core and cavity inserts**: the cavity (A) insert, that the plastic comes in through, and
  the core (B) insert, that the part is pushed off.
- **The parting surface follows the part's outline**: the split runs round the part where it is
  widest seen along the opening direction, at each place's own height, then straight out to the
  insert's edge; inside the part it goes through the part's own material, and across a hole as a
  shut-off. **Split vertical walls** along their middle, or at their bottom edge (a lid open
  underneath: the line goes round the rim, not across its side) or top edge. Or choose a flat
  parting.
- **Several cavities**: 2, 4, 6 or 8 copies of the part in two columns, fed from one sprue in the
  middle by runners along each row and a cross runner between the columns, each gated on its -v
  side. With a parting that follows the outline, each cavity sits in a pocket that follows its
  outline, and the rest of the parting is level with the gates, so the runners lie on it. The
  reply gives each cavity's flow length from the sprue and says if they are balanced (2 and 4
  are; with 6 and 8 the outer rows fill last).
- **The feed**: one cavity is **edge gated** on the side you choose (-X by default; a sprue
  tapered 1.5° a side, a cold-slug well, a round runner and a thin gate), or fed by a **direct
  sprue** into its top. The keys go on the other three sides.
- **Side actions**: where an insert would lock on the part (a hole or a hook in its side), the
  locked piece of the insert is cut out as its own body, a slider that pulls sideways (the
  shortest clear way of -u, +u, -v, +v, never through the gate's side, and clear of the keys if
  it can be), named *Side action 1*… With several cavities each cavity gets its own, but only out
  through the layout's outer sides (never through another cavity or the runners), so a hole that
  faces another cavity stays an undercut and is reported; 6 and 8 cavities have no steps left for
  side actions unless the parting is flat (6) or there are fewer cavities.
- **Press frame**: inserts of the size you give, centred on the sprue so it lines up with the
  press's nozzle, with a recess for the **locating ring** and a counterbore for a **sprue
  bushing**. A frame too small for the part and its feed is refused with the size it needs.
- **Shot and press numbers**: the plastic a shot takes (parts and feed, in cm³ and grams from
  the plastic's density), the area it presses on seen along the opening direction, and the force
  to hold the mold shut at the pressure you give (30 MPa by default) in kN and tonnes. Give your
  press's shot size and clamp force and it says when the mold needs more.
- **Ejector pin holes** up through the core to each part's underside, **cooling channels** in
  both inserts, **shrink allowance** (0.5% by default), **alignment keys** and **bolt holes**.
- **Checks**, read off the inserts as made: undercuts left (where a side action is needed but
  none could be made) and draft.

The curved split is built from sections round the part (up to 36; fewer with many cavities, to
stay inside what one run may do) and lofts, made into a plain solid so they don't clutter the
design; the inserts keep their own steps.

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

- Several cavities are copies of one part, gated on their -v sides (-Y opening along Z). Side actions leave by the layout's outer sides only.
- The curved parting is found on up to 36 rays round the part: very spiky outlines are followed
  roughly. Check the undercut report.
- The shot numbers are estimates: the clamp force uses the pressure you give, not a flow
  simulation.
- The analysis reads the part's triangles at 0.05 mm (coarser for very detailed parts), so very
  thin features can be missed.
- Lifters and full mold bases (plates, ejector box) aren't made.

## Build and test

See [AGENTS.md](AGENTS.md).

## Licence

MIT or Apache-2.0, at your option.
