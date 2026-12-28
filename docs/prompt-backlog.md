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

### The drone's city scanner body should lose its rear tail

- *Seen*: `d1_trainstation_02`, 2026-12-28, asked by the player: keep the city scanner as the drone's body (best look
  for its cost), but without the rear tail part.
- *Try it*: `drone spawn claude claude`, then look at it from the side.
- *Suspected*: a guess: the tail is part of the one skinned mesh of `models/combine_scanner.mdl` with bones of its own,
  so the drone's drawing would have to collapse or skip them; the game's own scanners (`zippy`) keep the tail.
- *Tried*: nothing in the code; no console command hides a part of the drone's body.
- *Where to look*: the drawing of the `drone` command's body.

### Two residents who meet in a narrow passage block each other

- *Seen*: `d1_trainstation_02` with its extension, the bathroom between the tub and the wall, 2026-12-28. `tv_walker`
  came out of the sauna while `sitter_sauna` stood at the light switch on his way in. She walked on the spot for about
  40 s, until her stroll ended; one of them should have stepped aside.
  On the stairs of the hall, 2026-12-28, two passers-by of the map (both `citizen_random_individual`), one on her way out
  and one to the couch upstairs, met head-on and stood there until the end of the evening, and `tv_walker` behind them.
  In the doorway of the old sauna `tv_walker` and `sitter_sauna` did for nearly three minutes, before the station got its
  other switches. In the hall's door to the basement they did for 100 s, once in the last two watched evenings.
- *Try it*: let the stroll and the habits run and watch both with `npc_dump`; it came once in five rounds.
- *Suspected*: whoever stands still makes room for the player only. Nothing sets `COND_GIVE_WAY`, here or in the
  Source SDK, so the installed game may do the same: the cure may be a wider passage or another place for the switch.
- *Tried*: nothing in the code. Another place for the switches does not cure it: stairs and doors are as narrow. A door
  whose open leaf does not stand between the doorway and the switch does help (the pool hall's).
- *Where to look*: `crates/hl2-simulation/src/ai/humanoid/push.rs`; in the map file `stroll_to_sauna`, the
  stairwell's and the bathroom's `switch.wall`.
- *Wanted*, asked by the player, 2026-12-28, on the 64-wide cellar stairs: NPCs give way or wait for a passage to be
  free, even if retail does not, at least while the map extension plugin is on. Proposed by the agent, not built: a
  head-on block picks one to yield (back out to a wide spot, wait, then go again, with a timeout); doors and stairs too
  narrow for two are claimed by one walker at a time; `map_ext status` warns of new passages too narrow to pass in.
  The player confirmed it for the backlog (2026-12-28), preferring the NPC behaviour to only avoiding tight openings.




