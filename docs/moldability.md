# Calling Moldability from MoldCraft

How **Check the part first** (`src/check.rs`) asks the [Moldability](https://github.com/mkinney/solidcraft-moldability)
plugin, and what SolidCraft's `plugin.run` needs and does. Found on SolidCraft 0.68.0 with real
installs of both plugins in a scratch folder. `python3 tools/moldability_check.py MOLDABILITY.zip OLDER.zip`
runs the cases again.

## What the call needs

```json
{"command": "plugin.run", "params": {
  "path": "<plugins folder>/moldability", "approval": "<hash>", "named": true, "entry": "check-part",
  "params": {"process": "injection", "material": "pp", "pull": "+z", "parting": 0, "bodies": ["Body1"]}}}
```

| Needed | Where MoldCraft gets it |
|---|---|
| The `plugin` command group | the permission "runs plugins", asked at install |
| `approval`, the hash of Moldability's package | `plugin.tools {"name": "moldability.check-part"}`, read anew each time |
| `path`, Moldability's own folder, whole | the user, once: no command tells a plugin where plugins are installed ([solidcraft#29840](https://github.com/tangency-labs/solidcraft/issues/29840)), and `plugin.inspect` is refused inside a plugin |
| Moldability's memory approved (512 MiB) | the user, when installing Moldability; read from `plugin.grants` |
| An entry that writes no file | `check-part`, in Moldability from 0.3.8 on ([CamCraftLabs#1228](https://github.com/mkinney/CamCraftLabs/issues/1228)) |

Moldability's older `check` can't be called: it exports a STEP file, and SolidCraft runs `plugin.run`
with no folders at all, whatever the user approved for either plugin.

One check costs MoldCraft one host call, and Moldability's own time does not count against
MoldCraft's 30 seconds.

## What happens in each case

A failed command ends the whole run on 0.68.0, so MoldCraft looks first. These are the smallest calls
that show each case:

| Case | Call | Reply |
|---|---|---|
| Not installed | `plugin.list {}` | no plugin with the id `moldability` |
| | `plugin.run` all the same | ends the run: `No such file or directory` |
| Turned off | `plugin.list {}` | `"disabled": true` |
| Older | `plugin.tools {"name": "moldability.check-part"}` | `{"tools": []}` |
| | `plugin.run` with `check` | ends the run: the folder ``is not a folder this command may use (it may use: none)`` |
| Not approved | `plugin.grants {}` | its record has no `memory_mib`; after a revoke there is no record |
| | `plugin.run` all the same | ends the run: `it asks for 512 MiB of memory, and plugins may use 128 MiB` |
| Another package than was approved | `plugin.run` with an old hash | ends the run: `approval does not match` |
| Moldability refuses (no such body, ...) | `plugin.run` | a normal reply: `{"schema": 1, "checked": false, "error": "...", "what_to_do": "..."}` |
| MoldCraft may not run plugins | `plugin.list {}` | ends the run: no command says beforehand what a plugin itself was granted |
| In a dialog's preview | `plugin.preview {}` | `{"preview": true}`: previews run without the permission, so nothing is asked |

## What MoldCraft keeps

After a call that worked, MoldCraft keeps Moldability's folder and the plastic chosen in its own user
settings (`user-storage@0.1`), with which MoldCraft package it was. The mold tools ask Moldability only
when that is there and from this same package (an update has its permissions approved anew), so someone who never used the
button, or did not allow the permission, gets the same runs as before.

**Two ways the check can still end a run**, both until SolidCraft tells a plugin the folder: a typed folder that
ends in `moldability` but is not there, and a kept folder that has moved since.

- The next run of any MoldCraft tool in the same session sees the failure in `plugin.last_failure`. If it was the
  kept folder, that run works and forgets the folder for good. If it was another one typed in the button, the good one stays.
- SolidCraft drops what a failed run wrote to the settings, and `plugin.last_failure` lasts only as long as the
  session. So if nothing of MoldCraft runs after the error, the next session has the same error once more.
- Giving the right folder in the button, or turning off **Check the part first** in the tool, ends it at once.
- Not tried: whether a dialog's preview in the app clears `plugin.last_failure` before the next run can read it.

SolidCraft counts each reading and writing of the settings as a host call; `host_calls` in a reply leaves those
out (one or two a run).

## The same numbers on both sides

| MoldCraft | Asked of Moldability |
|---|---|
| Opens along X, Y or Z | `pull` `+x`, `+y`, `+z` |
| Parting height, from the part's base | `parting`, a coordinate of the design: base + height, taken back from the grown cavity to the part |
| Parting that follows the outline | a flat plane at the part's widest section; the notes say so before the findings |
| Shrink % | not passed: Moldability takes it from the plastic chosen |
| Least draft, one number | not passed: the reply's `draft_used` has the angles Moldability asked for, outside and inside, and the notes give them beside MoldCraft's own |

A casting, shell or silicone mold is not filled under pressure, so there only draft and undercuts are told (asked
with polystyrene, which strips off the least undercut); for a silicone mold only undercuts, as a note, because the silicone
bends past them.

## An undercut that this mold does not have

Moldability sees the bare part and a flat parting. The mold can differ, so before its undercut is told as a
failure, MoldCraft looks at the mold it made:

| The mold | How the undercut is told |
|---|---|
| reports undercuts itself (`undercuts` in the reply) | as Moldability says |
| has side actions, and none is left | costly |
| has none, and a close look at its own cavity (hollow filled, insert in it) and its own parting finds nothing that holds | a note that says why, with how narrow a hook the look could miss |
| has none, but the close look finds something | as Moldability says |

The close look (`survey::look`) has 200 columns along the part's longer side. Against a flat parting it takes
anything 0.05 mm deep and two columns wide; against one that follows the outline, 0.3 mm deep and five columns
wide, because that surface is read between its rays. `moldability_severity` keeps Moldability's own word.

Tried on the casting, injection and shell cases in `tests/` with Moldability 0.3.8: 13 molds get such a note. In 11
each half was moved off in steps up to 45 mm and shared nothing with the part and insert (for `tube`, at most 0.5 mm³); the
other two are `tube` with two cavities, which can't be measured that way. Two molds that do hold keep the failure:
`shell-taper-raised-mark-parted-at-the-mark` (1666 mm³ shared) and `shell-rod-1200-through-its-middle` (5990 mm³).

## What the reply holds

`moldability` in a mold tool's reply, and the button's reply itself:

| Field | Meaning |
|---|---|
| `status` | `ready`, `missing`, `off`, `older`, `not_approved`; for the button also `folder_needed`, `wrong_folder`, `part`; for a tool also `no_steps_left`, `last_check_failed` |
| `version` | Moldability's |
| `checked`, `not_checked` | the parts checked (for the button: true or false), and why others were not |
| `findings` | worst first: `severity` (`unsafe`, `will_fail`, `costly`, `note`), `part`, `what`, `near` (mm), `fix`, `rule`, `moldability_severity` |
| `findings_left_out` | how many Moldability left out of a very long list |
| `material`, `pull`, `parting` | what was asked |
| `draft_used` | `outside_deg` and `inside_deg` |
