# Round mold: plan

A printed, bolted, rigid mold for parts that are round about one axis (bowls, planters, rings),
poured through one open face: concrete, GFRC, plaster. The idea and the way the jacket is found are
from [Mould Maker](https://github.com/Mechmoth/solidcraft-mould-maker) by Mot.

## What it makes

- A **jacket** round the outside, cut by planes through the axis into 2, 4, 6 ... 16 sectors that pull
  off sideways. The planes go right through, so the count is always even.
- A **plate** over the side away from the open face, with the plug that forms the hollow. Whole when it
  fits the printer, else cut into sectors halfway between the jacket's splits, so that each jacket
  sector is bolted to both plate pieces it spans and holds them together.

The fewest pieces that fit the printer and come off the part are chosen, or the sectors are given.

## How it is built

1. Read the part's triangles, slice them across the axis, and find radii inside the part's wall:
   outside them is jacket, inside is plug.
2. Make the whole block with its flanges on and every bolt and dowel hole through it, then cut the part.
3. Cut jacket from plate with one stepped tool inside the part's wall, then split each by planes. They part 0.5 mm
   below the part's far side, off its own flat rim; 0.1 mm where the outside widens toward it, which the plate
   would catch on.

Building the flanges and holes before the cuts needs no copy, pattern or join per piece, so 16 sectors
stay inside a run's 256 host calls.

## Refused before anything is made

- Faces that would hold a jacket sector or the plug (undercuts, side holes, a recess in the open face).
- An outside too far from round for a radius to stay inside the wall.
- Pieces too big for the printer at 16 sectors, upright and lying on the face of a joint, or bolts with no room.
- Flanges so thick that they end short of the bolts and dowels through them.

## Ways not taken

- **A sector built once, then patterned and joined** (Mould Maker): odd counts, but several calls a piece.
- **Two runs for a big mold**: two undo steps, and the second run has to recognize the first by name.

## Left for later

Plates cut into rings, a core pin for a side hole, tabs on the plate's own joints, a clay or silicone seal.
