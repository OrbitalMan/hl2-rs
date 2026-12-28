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




