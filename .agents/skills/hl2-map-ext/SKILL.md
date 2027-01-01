---
name: hl2-map-ext
description: Edits HL2-RS map extensions and reusable JSON templates for props, furniture, fixtures, lamps, materials, facades, rooms and brushes. Use to add or change these and check them live in a hidden game without rebuilding. Not for changing the plugin's Rust code.
---

# Map extension edits

Edit the file, check it with one command, look at one picture. This page is enough for most edits: do not read the plugin's source, `docs/plugins.md` or `docs/DESIGN.md` for them.

## Steps

1. For a door, window or room in a wall of the map, ask its building template first, and take the wall from there by name. The loader refuses a facade with numbers of its own on a map that has a template, so there is nothing to measure. A request that touches no such wall, such as a chair moved in a room, skips this.

   ```bash
   cargo run --release --locked -q --features survey -p hl2-map-extensions --example map_template -- d1_trainstation_02 -2529,-1120,320
   ```

   It tells the facade nearest to a place, or one by its `facade_id` or `building_id`; with the map alone, all buildings. See "The building template".
2. Read only the part you change: `grep -n '_id"\|"opening"' <file>`, then those lines. For the keys of one thing, read its part of `docs/map_ext.md`: `grep -n -A12 "door.hinged  " docs/map_ext.md`.
3. Make every change of the request in one go. Keep the player's comments and layout.
4. `python3 .agents/skills/hl2-map-ext/scripts/map_check.py --see <place>...` loads the file in a hidden game of its own and prints errors, what changed and what stands at each place. With `--see` it waits for the finished light (up to half a minute on the station); the map shows a draft until then. Fix what it names; repeat.
5. When the text is right, run it once more with `--shot` and open one picture, the one that shows the change. `--plain` leaves out the orange outline and its panel, to judge looks. For anything about light or shadow (a lamp, too dark, a hard edge, a shadow) take `--light` instead: two plain pictures, the place as it is and `<place>-light.png`, the same view in grey with its light alone. Dark in both: the light is missing. Dark only in the first: the texture is dark. Exposure still adapts, so compare places within one picture.
6. To check behaviour (a switch, a door, a lamp that breaks), write the steps once instead of single commands: `python3 .agents/skills/hl2-map-ext/scripts/map_test.py steps.txt` prints a short table. `--help` lists the steps; `plugins/hl2-map-extensions/game-tests/switches/` is an example.
7. `map_check.py --stop` when done. For a player already using the file, `map_ext reload` rereads it and its catalogs. From a fresh game or `map_ext builtin`, first run `map_ext load plugins/hl2-map-extensions/maps/d1_trainstation_02_ext.jsonc` (substitute the target file).

A place is a `facade_id` (from the street), `facade_id.N` (its opening N, from 0), a `room_id`, or an eye `x,y,z,yaw,pitch`. The check prints each place's eye numbers: change them for another angle. `--do "<console command>"` runs first and may be repeated, such as `--do "ent_fire main_1 Open"`. Another file: name it before the options. Outside a checkout's `maps/` folder it needs the `entities/` folder beside.

With a template-aware packaged game, **JSON/JSONC edits need no rebuild**, including new templates and model paths. The checker loads the file from disk. Rebuild for Rust changes or to refresh the embedded `map_ext builtin` copy.

## The building template

**Walls of the map come from its template; this is a rule the game enforces.** A facade is `"template": "<building_id>/<facade_id>"`, without `corner`, `facing`, `width`, `height` or `profile`. An opening over a painted window or door is `"template": "window_63_202"`, without `x`; its frame, width and height follow, and it may give its own `y`, `width`, `height`. Only an opening in bare wall has an `x`, counted from that wall's corner. A wall the file builds itself is `"wall_of": "<room_id>"` (or `"<building_id>/<room_id>"`) with its numbers, or has a `profile_of`.

**What you find out goes into the template, never only into your answer or the map file:**

| You | Then |
|---|---|
| looked at an opening marked "likely" and it is right | `map_template <map> confirm <facade_id> <opening_id>` |
| found one it lacks, or wrong numbers | `map_template <map> add <facade_id> window\|door <x,y,width,height> [arched]`; the same place corrects that opening and its id stays |
| learnt something else of a wall (a pipe behind it, a brush in the way) | `map_template <map> note <facade_id> <text>` |
| need a wall it does not have | `map_ext wall` in the game, in front of it: it adds the wall |

In the game's console these are `map_ext template confirm ...` and so on. They go to `<map>.measured.json` beside the generated `<map>.json`; making that again keeps them. Commit both with the map file. Never edit the generated one. A gap of the generator itself goes to task 23 of `docs/backlogs/map-extensions-backlog.md`.

The map as installed, measured: each building's facades, their doors and windows with their ids, storeys and the free room behind each. The answer ends with a building to paste, its windows opened and a room behind them.

- **certain** openings are measured: glass out of the texture, door entities, props and materials. Those marked "likely, look first" are guesses by size or partly covered; "not measured" names a picture with something on it. Look at these (`--see` with the eye it prints, `--shot`) before you use a number.
- An opening is the glass itself. A window with a frame around it says so in its descriptor (`"around": [side, below, above]`), and is placed by that.
- `"pose": [0, 0, 0]` on the building it prints is needed: a brush of that wall is no box (a mitred corner), and only a building with a pose cuts those. Coordinates stay the map's.
- Two facades of one building go into one entry of `buildings`: paste one and add the other's facade, openings and rooms, under new room ids.
- "no wall behind it": a real door or window with its hole already, so it is not in the building it prints.
- **From a shell the free space ignores what map files build**: before you use it on a map that has a file, look in that file or run `map_ext template` in the game, which names the rooms already there.
- "room up to" is the largest room that fits. "partly in the solid sky" is allowed, but look at it from outside, above too.
- A door in the ground, a wall in the way of a window, furniture in the street: it does not judge. Look.
- The files are in `plugins/hl2-map-extensions/map-templates/<game>/`, a building to a line: `grep` them for a material or an id. After a change of the generator, `map_template <map> anew` writes `<map>.json` again. They have nothing to do with the `"templates"` of descriptors.

## Adding props and fixtures

1. Under `plugins/hl2-map-extensions/`, search the map and `entities/` for the id or model path. Reuse an existing fixture directly, for example `"fixtures": [{"fixture":"armchair","x":232,"y":0}]` on a room wall. Confirm new models and materials exist in mounted content.
2. For a new fixture or variant, append **one** entry to `"descriptors"` in `entities/interiors.json`, even if only one map uses it today. Choose a unique id that says what it is, not where it stands. Skip separate fixture/model files and Rust registrations. The map file's own `"descriptors"` are only for what is fitted to one place of that map; a test refuses others. A shared piece that is wrong everywhere (seats, offset, light) is corrected in its one entry, never copied into a map file. A fault of the game itself goes to `docs/backlogs/prompt-backlog.md`, not into a comment of the map file.
3. Pick a template from `entities/interiors.json`. Use `prop` for solid furniture, `decor` for non-solid objects, `lamp` for a lit prop, and `panel` or `plaster` for surfaces. The first three create both the fixture and `<id>.model`. For multiple parts, use `model` for individual entities and list their ids in a `kind: "fixture"` descriptor (see `table.chess`). Boxes go in its `parts`, together with the models and the light they belong to (see `clock.wall`, `tv.plasma`).

Example variant of the existing floor lamp and its placement on a room wall:

```jsonc
// In the descriptors of entities/interiors.json
{ "id": "lamp.reading", "use": "lamp", "model": "models/props_interiors/furniture_lamp01a.mdl",
  "offset": [0, 33.6, 11], "light": { "brightness": 60 } }
// In the wall's fixtures
{ "fixture": "lamp.reading", "x": 80, "y": 0 }
```

Override only what differs. Objects merge by key, so brightness keeps the inherited color and falloff. Arrays such as `offset` replace the whole value. For repeated defaults, add a named entry under `"templates"` without an id. It can itself inherit via `"use"`. Keep placement in the map and model alignment in the descriptor. Check the room with `--see` and `--shot --plain` for clipping, orientation and light.

## Numbers

- Units are map units, z is up. A player is 32 wide and 72 high, the eye 64 up, a step at most 18, a storey here 128.
- `corner`, `min`, `max`, `origin` are map coordinates. On a wall `x` and `y` start at its bottom left corner as you face it, a facade from the street, a room's wall from inside. On a floor or ceiling they start at the room's `min`.
- A door's or window's `x`, `y` are its bottom left corner; a lamp's are its middle.
- `facing`: 0 is +x, 90 +y, 180 -x, 270 -y. Seen from the street, right is +y for 0, -x for 90, -y for 180, +x for 270.
- `x` on a wall from a map coordinate: how far it is from the left corner. The wall of the facade `main` (corner y -928, facing 0) has map y -868 at `x` 60.
- In a wall whose two faces bend, an opening's sides splay evenly; `x` and `width` count where the window or door stands. With one straight face they are square to that. There is no key for it.
- `depth` goes from the face it is listed on to the middle of the door or window.

## Where things go

| To change | Edit |
|---|---|
| a door or window onto the street | the facade's `openings`, with `to` the room behind |
| a door between two rooms | the wall of one of them, once; either room may have a curved `outline` |
| what a room's walls, floor, ceiling are made of | `style` of the room, storey or building, or `panel` of one surface |
| a floor, ceiling or wall that curves | `profile` of that surface; a bending footprint is `outline`; example `game-tests/curved/` |
| stairs outside | `stairs` of the facade's opening; they follow the door |
| stairs or a ladder inside | `links` of the lower room |
| a lamp | `fixtures` of a wall or ceiling |
| lamps that switch | `"circuits": { "hall": { "on": true } }` beside `buildings`, `"circuit": "hall"` on each lamp; try `--do "ent_fire hall_off Trigger"` (then `hall_on`) |
| a door that keeps light out | Every opening's door does; a glazed one, closed, lets light through its panes alone. Compare both states with `--do "ent_fire <door> Open"` |
| a wall switch for lamps | `{ "fixture": "switch.wall", "x": 40, "y": 48, "controls": ["hall"] }`, or `button.wall`; any other fixture with `"switch": true` too; try `--do "ent_fire <building_id>_switch.wall_<n>_button Press"`. Every room with lamps gets one: inside, beside the door on its latch side, `y` 48 over the floor people stand on, clear of open leaves, windows and furniture. More than 64 units from a ladder, or on the wall opposite it: Use takes a ladder in front of the player first. A hall with two entrances gets two, the second with `"switch": { "habits": false }`. `game-tests/light-switches/` presses each of the station's |
| a model that changes as lamps switch | `off_look` on its fixture, or `_circuit` and `_off_look` on an added entity: `docs/map_ext.md` |
| water, its level and its look | `waters` beside `buildings`; try `--do "ent_fire <water_id> Close"` (`Open`, `SetPosition 0.5`). Example `game-tests/water/` |
| a door from one building of the file into another | a facade of the second in the first one's wall: `wall_of` that room, `corner` on that wall's face, `facing` into the first; `opens: "in"`. Add a `brushes` box under the doorway: the floors end at either side of the wall, and no route crosses the gap. Example `hall_wall` of `station_cellar` |
| a pool in a floor | `basins` of the room, and `waters` with the same box in map coordinates, its top a few units under the floor; example `pool_hall` of `d1_trainstation_02_ext.jsonc` |
| anything that happens as a circuit turns on | an added `logic_relay` with `"targetname"` and `"_circuit"`: its `OnTrigger` fires |
| something far off that moves | an added `prop_dynamic` with `"in": "sky"`, then `ent_fire <name> SetAnimation <sequence>` |
| a jet, smoke or sound that runs with a circuit | `"targetname"` and `"_circuit"` in the keys of the added `env_smokestack`, `env_steam` or `ambient_generic` |
| a lamp that breaks | `"health": 5` on it; `map_ext reload` mends it |
| a lamp's shaft, glow, halo, sparks, flicker or cone | `"effects": { "beam": true, "glow": {}, "halo": true, "sparks": true, "pattern": true, "cone": { "outer": 30 } }` on it; `sparks` needs `health` |
| a material all over the map, how strongly materials reflect | `materials`, `reflections` beside `buildings` |
| the sky, sun disc and fog | `skybox`, `sun`, `fog` beside `buildings` or in a style; `--do "map_ext style"` prints the map's as keys to start from. `sun.position` also moves the light of the whole map and the shadows of what it reaches (`sun.shadows: true` gives those without a moved sun); `light` then scales the sun's and `sky_light` the sky's |
| another look of the map | `"styles": [{ "style": "night", "skybox": "...", "materials": {} }]` beside `buildings`; it may add buildings too; check it with `--style night` |
| something far off, past the level: a tower, a skyline | `"in": "sky"` on a building, a `brushes` entry, a `models` entry or a static prop, in coordinates as seen from the map; nothing there moves or is solid |
| a model standing by itself | `models` beside `buildings`: `{ "model", "origin", "angles", "scale" }` |
| a character, door, prop or other entity of the map removed, moved or changed | top-level (or a style's) `entities`: `{ "hammerid": 1234, "model", "origin", "angles", "keys": {} }`, or `"op": "remove"`; `map_dump near x y z r` gives the Hammer ID. A new one is `{ "op": "add", "class": "npc_barney", "origin": [x, y, z], "angles", "keys": { "targetname": "..." } }`, its origin at its feet. Names and outputs stay (`keys` may not set `classname`, `hammerid`, `targetname`). A scene or script that needs a removed one goes without it |
| a character that follows and stays by Use | on the added character `"OnPlayerUse": "<branch>,ToggleTest,,0,-1"`; a `logic_branch` with `OnTrue` / `OnFalse` to `Activate` / `Deactivate` an `ai_goal_follow` (`"goal": "!player"`, `"StartActive": "0"`); see `barney_bay` in the station file |
| furniture characters sit on | fixtures with `seats` (`couch`, `armchair`, `chair`, `lounge.set`, `bench.sauna`, `bench.station`); `seat_name` / `seat_group` where placed; a character uses them with that `hintgroup` and an `ai_goal_actbusy`, or `ForceNPCToActBusy` with `<seat_name>_seat0`. Do not spawn it overlapping furniture |\n| a tree, bench or post of the map | `remove_static_props`; `--do "map_ext props 200"` beside it lists them ready to paste |
| a chair, door or lamp model painted or glowing | `"look": { "tint": [200, 80, 60] }` where it is placed, or in its entity, prop or fixture descriptor (a door's is `door.wood`, not the opening `door.plain`); also `opacity`, `gloss`, `glow` |
| a tree or bench of the map recoloured | `look_static_props`: `{ "model", "origin", "look" }`; find them with `map_ext props` |
| the map's own walls and ground | `brushes`; `--do "brush_find <x y z> 32"` gives their bounds |
| a window's panes, bars, shape or motion | its descriptor in `entities/windows.json`; its size and glass where it is placed |
| model, material, light or speed | its entry in `entities/interiors.json` or `entities/<name>.json` |

Names: doors `door.plain`, `door.frosted`, `door.sliding`, `door.hinged`; windows `window.wood`, `window.tilting`, `window.tilting.station`, `window.arched`, and to fill a given size `window.tilting.narrow`, `glass.window`, `glass.frosted`; lamps `lamp.ceiling.dome`, `lamp.wall.cage`; links `stairs.wood`, `ladder.metal`; panels `wall.plaster`, `wall.indoor.plaster|tile|wood`, `wall.outdoor.brick|metal|siding|stone`, `floor.wood`, `floor.wood.planks`, `floor.metal`, `ceiling.plaster|wood|metal`.

## Door and window handles

Set `handle` on a moving leaf or window descriptor or on the opening. A placement overrides only the fields it gives. A turning door gets `handle.lever`, a sliding door gets `handle.pull` and a moving window gets `handle.window` on the room side. A picture with `painted_handle` set to `left` or `right` turns that default off, but `door.hinged` has a model grip over its painted one. Use `true` to add hardware anyway, or `false` to remove it.

For example, `"handle": {"fixture":"handle.knob","at":44,"inset":4.2,"sides":"both"}`. Measure `at` from the bottom or left of the edge opposite the hinge or slide direction; the default is 44 on doors and halfway on windows. Measure `inset` inward and `angle` clockwise from inward. Choose `room`, `other` or `both`. For a push bar use `handle.push_bar`. Check both open and closed. The fixtures in `entities/handles.json` are parts of installed door models (`part`, see `docs/map_ext.md`); one of your own may use boxes with +x inward and +z out of the face. Pictures of every kind: `game-tests/handles/steps.txt`.

Model doors (`door.plain`, `door.frosted`) take `"handle": "none"`, `"lever"` or `"push_bar"` at their built-in position. Omit the key on fixed glass and passages.

## Recipes

```jsonc
// A window over one painted on the facade, that tilts 10 degrees into the room:
{ "opening": "window.tilting.narrow", "template": "window_303_138", "depth": 5, "turn": 10, "to": "side2" }
// The same design in frosted glass, its pattern turned:
{ "opening": "window.tilting.station", "template": "window_303_10", "depth": 5, "glass": "glass.frosted", "angle": 90, "to": "bathroom" }
// Another design: descriptors in entities/windows.json, placed as "opening": "window.shop". 2 columns by 4 rows
// under an arch, the pane at the bottom left (as you face it) in red glass. Without "shape" it is a rectangle:
// A glass shows its material once across each pane; "texture": { "repeat": 256, "offset": [-65, 255] } tiles it in
// the wall's units instead (x right from the front, y up), so that panes share one picture:
{ "id": "glass.red", "kind": "glass", "classname": "func_breakable", "thickness": 0.4,
  "material": { "base": "models/props_c17/frostedglass_01a", "tint": [255, 40, 40] },
  "keyvalues": { "material": "0", "health": "1", "spawnflags": "0" } },
{ "id": "window.shop", "kind": "window", "width": 60, "height": 90, "shape": { "arch": { "rise": 14 } }, "glass": "glass.window",
  "frame": { "panel": "trim.wood", "width": 2, "depth": 3 },
  "grid": { "columns": 2, "rows": 4, "panes": [{ "column": 1, "row": 1, "glass": "glass.red" }] } },
// One that tilts, all of it in that glass:
{ "id": "window.tilting.red", "use": "tilting", "width": 40, "height": 60, "glass": "glass.red" }
// A door that opens away from whoever uses it:
{ "opening": "door.hinged", "x": 44, "y": 64, "to": "hall", "hinge": "left", "opens": "both" }
// A room; its wall towards the facade stands where the facade ends, whatever min and max say:
{ "room_id": "store", "min": [-3424, -1180], "max": [-3104, -936], "wall_max_y": { "openings": [{ "opening": "door.sliding", "x": 88, "to": "hall" }] } }
// Other paving: the brush is named by the bounds that brush_find gives:
{ "op": "paint", "brush": [[-3072, -1024, -15], [-2944, -768, 0]], "side": "+z", "material": "concrete/concretefloor019a" }
```

Colour, opacity, reflection or light of its own for one place: a material may be written as a look wherever one is named, `{ "base": "wood/wooddoor015a", "tint": [160, 60, 50], "opacity": 1, "gloss": 0.2, "glow": 0 }`, with only the keys that change. For glass, make a `glass` descriptor with that material and name it as the `glass` of the window, of one pane of its grid, or of one of a door's `windows`. In a command: `wood/wooddoor015a?tint=160,60,50`.

A new facade: paste the building its template ends with and change it. Where the template has no such wall, or another edit already stands behind it: `--see x,y,z,yaw,pitch --do "setpos ..." --do "setang ..." --do "map_ext wall"` in front of the wall measures it on the running map and prints a building too (`setpos` takes the feet, 64 under the eye).

## Reading the answer

- `keeping the previous set`: the file was refused; the path before it says where (`station_west/facades/main/openings/2`).
- `VMT absent`: that material is not installed. `--do "brush_materials <part of a name>"` lists those that are. After `loading the map again` (water and two-layer materials need that) missing materials are not named: look.
- `nothing differs`: the file is as it was loaded last, or the wrong file was edited.
- `in view` counts the brushes each part of the file made. Doors, glass and lamps are entities and not among them: use the picture.

## Before a commit

`cargo test --locked -p hl2-map-extensions`. New keys or names also go into `docs/map_ext.md`. Never commit the player's own uncommitted edits of a map file unasked.
