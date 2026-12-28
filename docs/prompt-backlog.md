# Prompt backlog

What somebody at the game found, or a `prompt` agent could not fix, on whichever map. The in-game agent reads and edits
this file as `backlog`, when the game runs from a checkout.

- **Add an entry** when the cause is in the game's code or in more than one map file, when a workaround was left in a
  map file, or when the player asks for one. First look for an entry of the same fault and add to that one. What an edit
  of the map file fixes needs none.
- **An entry** goes to the end of "Open", under a heading of one line, with these points, short and in English:
  *Seen* (map, place, date, what happened and what should have), *Try it* (the console lines that show it), *Suspected*
  (say what is a guess), *Tried* (also what did not help), *Where to look* (map file entry, catalog, console output).
- **Taking one out:** whoever fixed it and saw it work in the game removes the entry in the same change; the history of
  the file keeps it. An agent in the game that fixed one with an edit of its own does so too. Not seen working: leave it
  and add to *Tried*.

## Open

### Two residents who meet in a narrow passage block each other

- *Seen*: `d1_trainstation_02` with its extension, the bathroom between the tub and the wall, 2026-12-28. `tv_walker`
  came out of the sauna while `sitter_sauna` stood at the light switch on his way in. She walked on the spot for about
  40 s, until her stroll ended; one of them should have stepped aside.
  On the stairs of the hall, 2026-12-28, two passers-by of the map (both `citizen_random_individual`), one on her way out
  and one to the couch upstairs, met head-on and stood there until the end of the evening, and `tv_walker` behind them.
  In the doorway of the sauna `tv_walker` and `sitter_sauna` did for nearly three minutes, before the station got its
  other switches.
- *Try it*: let the stroll and the habits run and watch both with `npc_dump`; it came once in five rounds.
- *Suspected*: whoever stands still makes room for the player only. Nothing sets `COND_GIVE_WAY`, here or in the
  Source SDK, so the installed game may do the same: the cure may be a wider passage or another place for the switch.
- *Tried*: nothing in the code. Another place for the switches does not cure it: stairs and doors are as narrow.
- *Where to look*: `crates/hl2-simulation/src/ai/humanoid/push.rs`; in the map file `stroll_to_sauna` and the
  bathroom's `switch.wall`.

### A route to a place below or above ends on the wrong storey

- *Seen*: `d1_trainstation_02` with its extension, 2026-12-28, once in an evening. `sitter_sauna` came from the upper room
  `side2` and sat on its floor right above the sauna's bench, 128 units too high. `tv_walker`, sent from there to
  `stroll_to_sauna`, walks to the place above it and is then at once in the sauna, through the floor.
- *Try it*: `ent_fire stroll_to_sauna BeginSequence` while `tv_walker` is in `side2`, and watch her with `npc_dump`.
- *Suspected*: the end of a route counts as reached across the floor, whatever the height.
- *Tried*: nothing.
- *Where to look*: `goal_connector` in `crates/hl2-simulation/src/npc/graph.rs`.
