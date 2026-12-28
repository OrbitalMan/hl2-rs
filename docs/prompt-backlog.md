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

### Drone wishes: clipping, staying with the player, speaking

- *Seen*: `d1_trainstation_02` with its extension, 2026-12-28, reported by the player, who then asked to backlog the
  drone ideas. The drone was sent into a ceiling and later into the floor, and the agent did not notice. The player
  also wanted it to talk to them while they prompt. It should keep clear of brushes, or say that it is inside one.
- *Try it*: `drone go <name> x y z` to a point inside a ceiling: it goes there without a word. `drone say <name>
  novaprospekt.al_cozy` fails with `vo/novaprospekt/al_cozy.wav could not be read`.
- *Suspected*: wishes, drawn from this session's console, not faults in the drone's flying through walls: `drone go`
  and `drone pos` report when the body overlaps a brush, with an optional keep-clear mode; the drone can stay after a
  request ends, to speak while the next one is typed. The unread wave is a guess: a sound script naming a file that
  the installed game lacks.
- *Tried*: nothing in the code; `drone geometry` shows an overlap only when asked.
- *Where to look*: the `drone` command (`go`, `pos`, `say`) and the drone's lifetime at the end of a request.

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

### Ivy in front of a glossy pane looks as if it were behind it

- *Seen*: `d1_trainstation_02` with its extension, the two arched windows by the ivy on the square, 2026-12-28. The ivy
  is a layer of its own (`window.poplar`) about 0.8 outside the glass, but the glass's sheen lies over its leaves.
  A glass has one material, so gloss on the ivy pane itself made the leaves shine and left the clear part dull.
- *Try it*: `setpos_eyes -1375 -1235 120`, `setang -8.7 44.2`.
- *Suspected*: a guess: see-through surfaces this close are not drawn from back to front.
- *Tried*: the ivy 0.45 and 0.85 outside the glass, and its openings listed before and after the glass: no difference.
  A placed brush with `decals/ivy03?gloss=0` in front of the glass was drawn under the sheen too, while one with the
  cut-out `models/props_foliage/ivy01` hid the glass behind its leaves (but is no look-alike). So the likely cure is in
  the drawing order of blended surfaces, or a cut-out (alpha test) key for a look.
  The map file keeps the second opening in the same hole as a workaround; each reload then reports "no wall of the map
  is there" for openings 3 and 4 of `square_front`, though they are built.
- *Where to look*: `glass.poplar`, `window.poplar` and `square_front` in the map file; the drawing order of glass. A
  glass descriptor with a second, unglossy layer would replace the workaround.
- *Asked by the player*, 2026-12-28: gloss set separately for a surface's material and for the decal or cut-out on it,
  so one pane has glossy glass and matt ivy. The player also proposed the ivy on both faces of a separate thin,
  invisible, non-solid brush: a see-through layer in front of the glass again, as in the placed brush under *Tried*.
- *Wanted*, the player's words, 2026-12-28: the panes should work just like the painted windows of the same front
  (look up from `setpos -1410.8 -1187.8 0; setang -59.9 25.3 0`), where the glass has gloss and the ivy decal on it
  has none.
- *Also tried*: the map's `infodecal` alone, without the ivy panes, at 4.25 and 1.55 units from the glass: it lands on
  wall and frames, never on the built panes. So a second fix would be decals that project onto built glass, matt
  over its sheen as on a wall.

### The HUD's flashlight indicator stays up with infinite aux power

- *Seen*: `d1_trainstation_02`, 2026-12-28, reported by the player: with `sv_infinite_aux_power 1` the flashlight
  indicator on the HUD does not disappear. It should.
- *Try it*: `sv_cheats 1`, `sv_infinite_aux_power 1`, then `impulse 100` to switch the flashlight on and off (with the
  suit).
- *Suspected*: a guess: the indicator's visibility does not take the cvar into account.
- *Tried*: nothing; not reproduced by the agent.
- *Where to look*: the HUD's code for the flashlight and aux power display, and what reads `sv_infinite_aux_power`.

### A map style cannot change the baked light, so night still has daylight

- *Seen*: `d1_trainstation_02` with its extension, the style `night` on the square, 2026-12-28, reported by the player.
  The sky, moon and fog turn to night, but the lightmaps and the light on props stay those of day: sunlit walls and
  street, daytime shadows. It should be lit as at night.
- *Try it*: `map_ext reload night`, then look around the plaza; `map_ext reload` goes back to day.
- *Suspected*: the styles of `docs/map_ext.md` have no key for the map's own light (`sun.position` moves only the disc
  and the shadows of moving things). Likely needs code: a style key that scales and tints the baked light of sun and
  sky, or bakes it anew, with lamps left bright.
- *Tried*: only dark fog starting behind the eye (in the style now), `env_tonemap_controller SetTonemapScale 0.2` and
  a blue `env_fade`; none of these relights anything. Not tried: tinting each material in the style's "materials".
- *Where to look*: `styles` in the map file; "THE MAP ITSELF" in `reference`; the code for lightmaps and tone mapping.

### Patches of light stay stranded on the dark cellar stairs

- *Seen*: `d1_trainstation_02` with its extension, the stairwell up from the station cellar, 2026-12-28, reported by the
  player. With the stairwell lamp off (`stairwell.station_cellar_lamp.ceiling.dome.dim_0_unlit` shown), patches of cold
  light stay on the upper right wall and the top steps, with no visible lamp for them. They should not be there.
- *Try it*: `setpos -3457.3 -704.8 -96; setang -24.3 -1.9 0`, with the stairwell's lights switched off.
- *Suspected*: a guess: light from a lamp or daylight elsewhere comes through walls or floor, or a light of the stairs
  is not on the `stairwell` circuit.
- *Tried*: nothing; the source of the light has not been traced.
- *Where to look*: the lamps and `switch.wall` of `station_cellar` in the map file, the catalog `lamp.ceiling.dome`; the
  lights around the stairs, among them the crosshair's wall `station_cellar/ground/stairwell/wall_max_x`.

### Metal scraping loops play on the empty square

- *Seen*: `d1_trainstation_02` with its extension, the square by the player start, 2026-12-28, the player asked "what's
  that noise?". Four `SolidMetal.ScrapeRough` loops played on at ground level with no entity, for 20 s and more, and
  nothing was to be seen at the nearest one. A scrape should stop when nothing scrapes.
- *Try it*: `drone listen player recent 500`; the places were (-2903, -1108, 1), (-2587, -977, 4), (-2572, -1151, 1)
  and (-2648, -1348, -1).
- *Suspected*: a guess: friction loops of physics objects that were removed or went to sleep without stopping them.
- *Tried*: nothing; what started them has not been traced. `drone geometry` showed no physics prop near the nearest.
- *Where to look*: the start and stop of physics scrape sounds.

### A slanted shadow hangs under the ceiling on the pool hall's wall

- *Seen*: `d1_trainstation_02` with its extension, the station cellar's pool hall, 2026-12-28, reported by the player.
  A narrow, slightly slanted dark band runs down from the ceiling on the tiled wall (about x -3265, y -768, z -10 to 32),
  with nothing in the room to cast it. The wall should be evenly lit. May share its cause with "Patches of light stay
  stranded on the dark cellar stairs" (the player's suggestion).
- *Try it*: `setpos -3405.3 -928.1 -98.3; setang -9.2 41.6 0`; straight on: `drone go <name> -3265 -940 -30 -9.9 90`.
- *Suspected*: a guess: the shadow, or a gap in another lamp's shadow, of something beyond the wall or ceiling (a lamp's
  light passing through them), for instance of the things on the floor above, such as `station_west_suitcase_5` at
  -3253 -776 74.
- *Tried*: nothing; seen from two places, neither the caster nor the lamp has been traced.
- *Where to look*: the dome lamps of `station_cellar` and of the floor above it, the catalog `lamp.ceiling.dome`; the
  wall `station_cellar/basement/pool_hall/wall_max_y`.

### The plaza scanner hovers on one spot behind the Combine gate

- *Seen*: `d1_trainstation_02` with its extension, 2026-12-28, the player asked "is this scanner stuck?" and called it an
  AI bug. `pathscanner_1_scanner` stayed around (-1860, -440, 250 to 320) from map time 3700 to 3955 at least, in
  `SCHED_CSCANNER_SPOTLIGHT_HOVER` with over 5500 schedule changes. It should move on along its route. At 3975 it was
  seen in `SCHED_CSCANNER_MOVE_TO_INSPECT`, down at z 214, and by 3991 it was back on the same spot.
- *Try it*: `npc_dump 1200` a few times, some seconds apart; `drone go <name> -1700 -800 250`,
  `drone look <name> -1856 -430 270`.
- *Suspected*: a guess: it cannot get past the barricade, or its next path point or inspect target is never reached.
- *Tried*: nothing; its path points and target have not been traced.
- *Where to look*: the city scanner's schedules and flying to its `path_corner`s (the first is
  `pathscanner_1_path_1`).

### A passer-by retries an unreachable seat for ever behind the gate

- *Seen*: `d1_trainstation_02` with its extension, 2026-12-28. A `citizen_random_individual` stood at (-1844, -320, -4)
  with over 7500 schedule changes, `SCHED_FAIL` after `TASK_ACTBUSY_GET_PATH_TO_ACTBUSY`, forced to
  `ACT_BUSY_SIT_CHAIR` at (-3164, -960, -96). She should give that seat up and take another or leave.
- *Try it*: `npc_dump 1200`, then `npc_dump id <her id>` twice; `schedule_changes` climbs.
- *Suspected*: a guess: the forced hint is kept after the path fails; the seat, likely one of the extension's in the
  station cellar, has no route from there.
- *Tried*: nothing.
- *Where to look*: the actbusy behaviour's handling of a failed path; the map's actbusy goal (id 386, search range
  9999) and the seats it may pick.
