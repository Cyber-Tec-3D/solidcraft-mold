# Example parts: one for each kind of mold

New to MoldCraft? Take a part from this page, use the settings beside it, and compare your result with
the numbers. The parts are our own plain shapes, free to use under this repository's licences.

**To try one:** open the part's link, download the file (the *Download raw file* button), and open it in
SolidCraft. Choose the tool on the **Mold** tab and change only the settings listed. Everything else
stays as it comes.

| Part | Tool | What it shows |
|---|---|---|
| [Checkers piece](#checkers-piece-an-open-mold) | Casting mold | the simplest mold: one open piece |
| [Chess pawn](#chess-pawn-a-mold-in-two-halves) | Casting mold | two halves with keys, a spout and vents |
| [Board game pawn](#board-game-pawn-a-silicone-box) | Silicone box | a box to pour silicone in |
| [Acorn](#acorn-a-thin-silicone-layer) | Silicone mold | a thin layer of silicone in a rigid shell |
| [Sensor housing](#sensor-housing-an-injection-mold-with-a-slide) | Injection mold | core, cavity, and a slide for a side opening |
| [Keychain tag](#keychain-tag-two-plain-blocks-for-a-hand-press) | Injection mold | two plain blocks for a hand press, and raised letters |
| [Keychain on a steel disc](#keychain-on-a-steel-disc-insert-molding) | Injection mold | plastic molded round a metal part |
| [Travel bottle](#travel-bottle-a-blow-mold) | Blow mold | two halves round a hollow bottle |

There is also [a base plate for a press frame](#base-plate-for-a-press-frame): not a mold, but a plate to make for a
small press.

The numbers come from SolidCraft 0.68.0, and tests check the main ones on every change. **Nobody has cast or
molded a part from these molds yet**, so they show what the tools make, not a proven recipe.

## Checkers piece: an open mold

![An open mold with the shape of a checkers piece in it, beside a plain plate](examples/checkers-piece.png)

Part: [checkers-piece.sc](../tests/checkers-piece.sc), 32 mm across and 7 mm high, 4.69 cm³.

**Casting mold**, with:

| Setting | Value |
|---|---|
| Pour spout | off |
| Air vents | 0 |
| Registration keys | off |
| Clamp bolt holes | off |
| Lay out for printing | on |

**Why:** the back is flat and the walls slope, so the piece comes out of one open mold. You pour into
the open side, so it needs no spout, vents, keys or bolts.

**Expect:** a block of 56 × 56 × 31 mm in two pieces, and no undercuts. *Mold top* is the mold.
*Mold bottom* is only a flat plate: you can leave it out.

## Chess pawn: a mold in two halves

![Half of the chess pawn's mold, with the spout at the top and a vent beside it](examples/chess-pawn.png)

Part: [chess-pawn.sc](../tests/chess-pawn.sc), 30 mm across and 45 mm high, 10.47 cm³.

**Casting mold**, with:

| Setting | Value |
|---|---|
| Opens along | Y (front and back) |

**Why:** the rims and the collar would lock in a mold that opens up and down. Split through its middle,
the pawn comes out of both halves.

**Expect:** a block of 54 × 54 × 69 mm, 3 keys, 4 bolt holes, a spout at the head, 2 vents, and no
undercuts.

**Watch for:** air under the foot's rim. The two vents start higher up, so they do not reach it.

## Board game pawn: a silicone box

![The pour box cut open, with the pawn standing on its floor](examples/game-pawn.png)

Part: [game-pawn.sc](../tests/game-pawn.sc), 15 mm across and 25 mm high, 2.06 cm³.

**Silicone box**, with the settings as they come.

**Why:** the pawn stands on the floor of the box, so its foot becomes the opening you pour into later.

**Expect:** 35 × 35 × 35 mm inside, and 40.8 ml of silicone to fill it. The tool tells you to mix a
little more than that.

**Watch for:** the head is 10 mm and the neck under it about 6.7 mm, so the silicone must stretch by
about half to let the head go. The tool does not warn about this. You may have to cut the mold down
one side.

## Acorn: a thin silicone layer

![The mold cut open: the acorn, the silicone round it, and the two rigid halves](examples/acorn.png)

Part: [acorn.sc](../tests/acorn.sc), 34 mm across and 46 mm high, 20.32 cm³.

**Silicone mold**, with the settings as they come.

**Why:** the cap's rim is the widest place, so the rigid halves part there and both pull straight off.
The stem is the highest point, and the pour hole for the silicone is right above it.

**Expect:** a block of 64 × 64 × 76 mm, a silicone layer 5 mm thick, 3 keys, 2 vents, no doors and no
undercuts. It takes **26.8 ml** of silicone (mix about 33 g). The Silicone box, with *Up on a stalk* so
that the silicone also goes all round, takes 171.8 ml for the same acorn.

**Watch for:** the silicone closes round the whole acorn, and the tool does not say so.

- **Before you pour:** nothing holds the acorn 5 mm above the floor of the mold. Hold it there yourself,
  for example on a few small pieces of cured silicone 5 mm thick.
- **After it cures:** the silicone has no opening. The pour hole stops at its outside. Cut the silicone
  open to take the acorn out, and cut a hole into it to pour your casting.

**If you try your own part:** when the mold opens along X or Y, the tool keeps a place free for a key at
the top, and the pour hole can move off the middle. Look where it went before you print.

## Sensor housing: an injection mold with a slide

![The core insert with its slide, and the cavity insert, laid out side by side](examples/sensor-housing.png)

Part: [sensor-housing.sc](../tests/sensor-housing.sc), 60 × 40 × 20 mm, open underneath, 11.67 cm³. The
walls are about 2 mm thick. Outside, they lean in by 1.5° both up and down from a line halfway up. One
wall has a slot of 12 × 6 mm for a cable, just above that line.

**Injection mold**, with:

| Setting | Value |
|---|---|
| Lay out for printing | on |

**Why:** the housing is widest halfway up, so the mold parts there, and both halves come off the sloped
walls. The slot would lock it in the mold, so the tool makes a slide. The slide sits on the core, right
at the parting line. As the mold opens, the angle pin pulls it out sideways.

**Expect:**

| What | Value |
|---|---|
| Block | 102.3 × 70.2 × 50.1 mm |
| Pieces | *Core insert*, *Cavity insert*, *Side action 1* |
| Keys, bolt holes, ejector pins | 3, 4, 4 |
| The slide | pulls to +Y, 4 mm angle pin, with a heel that locks it shut; the mold must open 13.1 mm to pull it clear |
| Undercuts left | none |
| Shot | 12.46 cm³ with the feed, 13.1 g at 1.05 g/cm³ |
| Clamp force | 73 kN at 30 MPa in the cavity (an estimate) |
| Too little draft | 0.25 % of the surface: the two short sides of the slot, which the slide frees |

**If you try your own part:**

- **Do not choose *Flat, at the widest section*** for a box that is open underneath. That goes by the most
  material in a cut, which is the solid roof here, and the walls then lock in the core.
- **A round hole in a sloped wall may not work.** With an 8 mm round hole in place of this slot, the tool
  stopped with an error.

## Keychain tag: two plain blocks for a hand press

![The flat bottom block, the top block turned over to show the tag and its letters cut into it, and the tag](examples/keychain-tag.png)

Part: [keychain-tag.sc](../tests/keychain-tag.sc), 60 × 22 mm and 3 mm thick, with a 5 mm hole for the ring and
the word KEY raised 1 mm. 3.95 cm³.

**Injection mold**, with:

| Setting | Value |
|---|---|
| Two plain blocks | on |
| Press | LNS 150A, or your own press |
| Shrink allowance | 0.5 %, as it comes. The dialog names a value for some other plastics |

**Why:** the back is flat and every wall slopes 3° the same way, also in the hole and on the letters. So the
whole tag lies in the top block, and the bottom block is a flat plate with half of the channel for the
plastic. The letters look mirrored in the block. That is right: they read the right way on the tag.

**Expect:**

| What | Value |
|---|---|
| Saw | two blocks of 100 × 54 mm, the top 20 mm thick, the bottom 15 mm |
| Drill, blocks clamped together | two 8.2 mm holes for loose 8 mm pins, and the 5 mm sprue, 15 mm deep |
| Shot | 4.41 cm³: the tag, 0.5 % bigger, is 4.01 and the feed is 0.40 |
| Press | fits the LNS 150A by size and shot. Measure where its nozzle meets the blocks, as the reply says |
| Undercuts, walls with too little draft | none |

**The cutters it needs:**

| Where | Widest cutter that fits |
|---|---|
| Letters | **2 mm**. They are 1 mm deep, at the bottom of a 3 mm pocket, so it must reach 4 mm down |
| Vent | **1.27 mm** (0.05 in), the smallest in the blocks. It is only 0.02 mm deep |
| Gate | 3 mm, 1 mm deep, in the top block only |
| Runner | 4 mm ball end, half in each block |

The sloped walls need a tapered cutter of 3° a side, or many thin steps that you polish smooth afterwards.

**What to do with the first parts** (from [notes of people with small presses](https://github.com/Cyber-Tec-3D/solidcraft-mold/issues/12)):

- Wear what your press's manual asks for, and take temperatures from it and from the plastic's data sheet.
- Throw the first few parts away: the mold is still cold. Or warm the mold first.
- An end of the tag is missing? Trapped air, a cold mold or too little plastic can each cause it. Look at the
  vent first.
- A thin skin of plastic round the edge (flash)? You pulled too hard, or the blocks were not clamped well.
- The tag sticks? Look for cutter marks on the sloped walls and polish them out.
- Snap or cut the feed off at the gate. The mark it leaves is on the end with the ring.
- Write down the settings that gave a good part. They do not carry over to another press.

**If you draw your own tag:** give every wall some slope, keep the letters as wide as your cutter or wider, and
round the ends of their strokes. Keep them away from the edge too: on a real tag, a letter 0.3 mm from the edge
left a bump. Our 3°, 2 mm and 1 mm are our own choice, not limits from a book.

## Keychain on a steel disc: insert molding

![The two halves of the mold, open, with the disc lying in one of them; in front, the finished keychain and the disc](examples/keychain-on-disc.png)

Part: [keychain-on-disc.sc](../tests/keychain-on-disc.sc), two bodies:

- ***Disc***, the metal: 3 mm stainless steel, 16 mm across. Its hex hole, 6.5 mm across the flats, turns a
  1/4 in screwdriver bit. Six notches in its edge fill with plastic, so it cannot spin.
- ***Keychain***, the plastic: a ring 24 mm across, with a 5 mm hole for the key ring. It covers the disc's edge
  by 1.5 mm on both faces, so the disc cannot fall out. 2.43 cm³.

**Injection mold**, with:

| Setting | Value |
|---|---|
| Parts | Keychain |
| Insert | Disc |

**Why:** every wall of the plastic slopes 2° both ways from the middle, so the mold parts there. A round post in
each half closes on the bare middle of the disc. On each post stands half of a hex pin. You lay the disc on the lower
one: it keeps the disc in the middle. The key ring's hole runs the way the mold opens, so it is a pin in
each half and needs no slide.

**Expect:**

| What | Value |
|---|---|
| Block | 75.5 × 54 × 36 mm in two pieces, *Core insert* and *Cavity insert* |
| Bare metal the mold closes on | 184.4 mm²: both faces inside the ring, and the walls of the hex hole |
| Shot | 2.95 cm³: the plastic is 2.43 and the feed is 0.52. The steel, 0.45 cm³, is left out |
| Ejector pins | 2 of the 4 asked for. There is no level room for more |
| Undercuts, slides | none |
| Too little draft | 3.7 % of the surface: the walls of the hex hole, where the mold touches steel and no plastic |

**Watch for:** the plastic is thin round this disc, and it may crack, perhaps only later.

- Plastic shrinks as it cools and the steel does not, so the ring stays under tension.
- The tool's rule is a boss of 1.5 times the insert's diameter. This ring just meets it (24 mm round 16 mm), so
  the tool says nothing. It measures where the ring is widest. With the slope, the ring is 23.8 mm across at its faces.
- That rule is the least that can work. The ring's wall is 4 mm, a quarter of the disc's diameter. A stricter table (Gordon,
  *Total Quality Process Control for Injection Molding*, 2nd ed., p. 495, from
  [our notes on this](https://github.com/Cyber-Tec-3D/solidcraft-mold/issues/24#issuecomment-7984207230)) asks for
  a wall as thick as the insert's whole diameter in ABS, nylon and PP: 16 mm here, so a ring 48 mm across.
- The notches' sharp corners, and the corners of the disc's edge, make a crack more likely. Round them if you can.
- Nobody has molded this keychain yet. Make a few, turn a bit hard in them, and keep them for a while before
  you trust one.

**If you change it:** every size is a parameter. For a wider ring, raise `ring_d` and `key_x` together. We made the
mold for `ring_d` 48 mm with `key_x` 28.5 mm, in SolidCraft only: a boss of 48 mm, 10.75 cm³ of plastic, a block of
99.5 × 78 × 36 mm. With `key_x` left at 16.5 mm, that ring cannot be drawn ("sqrt of a negative number").

- **Measure your disc** and set `disc_t` and `disc_d` to what you measured. The tool refuses a disc that is thicker
  than its place. For one that leaves a thin space over or under it, it makes the mold, and a note says about how
  wide the space is and where. Look there before you cut: the mold fills it with a thin edge that can lock under the
  plastic or the disc.
  The tool only knows the drawing, not your real disc: one that is thicker keeps the mold open, and a thinner one lets
  plastic in between.
- **Do not choose the direct gate** for this ring. The tool puts that sprue so near the opening that its foot
  hangs 1.4 mm over the edge, and you would have to trim it there.

## Travel bottle: a blow mold

![One half of the blow mold, with the neck open at the top and the flash pocket under the base](examples/travel-bottle.png)

Part: [travel-bottle.sc](../tests/travel-bottle.sc), 44 mm across and 86 mm high, with walls of 1.5 mm.

**Blow mold**, with the settings as they come.

**Why:** the bottle is round, so it parts through its middle. The rounded shoulder and base have no sharp
corners for the plastic to be blown into.

**Expect:** two halves, together 74.9 × 74.9 × 107.7 mm, with 3 keys, 4 bolt holes, 2 vents and 2
cooling lines. The bottle holds **90.3 ml** to the top of its neck and takes 17.8 cm³ of plastic. Its
blow-up ratio is 2.2. The tool gives no limit for that number: check it against your plastic.

## Base plate for a press frame

![A flat plate with two rows of four bolt holes, one along each long side](examples/base-plate.png)

Plate: [base-plate.sc](../tests/base-plate.sc), 190 × 172 × 12.7 mm, aluminum. No tool is needed: it is drawn ready.

**What it is for:** a small press on a frame of 2020 aluminum extrusion can bend when you pull the handle. This plate
ties the front and back bars of the frame's base together, and gives you a flat place to bolt a vise down. It was
drawn for the base of a Buster Beagle MK3.

> **Nobody has made this plate yet, and the distance between its rows comes from drawings. Measure your frame before
> you cut anything.**

| What | Value |
|---|---|
| Bolts | eight M5 cap screws: two rows of four |
| From bolt to bolt in a row | 50 mm |
| From row to row | **148 mm: measure yours**, from the middle of the front bar's slot to the middle of the back bar's |
| Holes | 5.5 mm through, with a pocket of 10 mm across and 5.5 mm deep for the screw's head |
| Plate left under the head | 7.2 mm, so a screw reaches its length less 7.2 mm into the frame |
| Weight | 1.1 kg at 2.7 g/cm³ |

**If your frame is different:** open the design's parameters and change `row_distance`. The plate and its holes follow,
with 12 mm of plate outside each row. `bolt_distance` works the same way. `thickness` does too, from 12.7 mm up:
the pocket for the screw's head stays 5.5 mm deep, so what is left under the head is the thickness less 5.5 mm. A
thinner plate leaves less than the 7.2 mm above. **At 5.5 mm or less nothing is left, and SolidCraft does not warn
you:** the eight holes come out 10 mm wide all the way through, and the screw heads fall through them.

**Holes for the vise are left out on purpose**, because every vise is different. Put your vise on the plate, under
the nozzle, and mark its holes from there.

## More to try

| Part | Tool and settings | What it shows |
|---|---|---|
| [knob-on-nut.sc](../tests/knob-on-nut.sc) | Injection mold; *Parts*: Knob, *Insert*: Nut | plastic molded round a metal nut |
| [Pipe spool set](pipe-spool-set.md) | Sand core and Sand frames | every piece of a sand mold, in one design |
| [checkers-piece.sc](../tests/checkers-piece.sc) | Color Amounts; 12 pieces, metal powder, brass | how much resin and powder to weigh |

## Where the files are

Each part is a short command script in [tools/parts](../tools/parts), and each mold has a test case in
[tests](../tests) with the same settings and numbers. The base plate's case checks its size and volume. AGENTS.md says
how to run them.
