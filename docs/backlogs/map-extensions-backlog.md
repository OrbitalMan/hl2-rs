# Map extension backlog

Tasks for `plugins/hl2-map-extensions` from the owner's request of 2026-12-22: shared fixtures, openings in curved walls, lamps with switches, one material and window vocabulary, handles. They are listed in the recommended order. Causes come from reading the code at `391c7064`. Nothing was tried in the game.

Tasks 15 to 19 are from the owner's second request of the same day: map styles, the sky and the sun, and a `prompt` command. They were written from the code at `f5ce01b1`. Task 20 came later that day.

Short paths: `ext/` is `plugins/hl2-map-extensions/src/`, `kit/` is `plugins/hl2-map-extensions/entities/`, `edit/` is `plugins/hl2-map-edit/src/`, `host/` is `crates/hl2-bevy/src/`, `sim/` is `crates/hl2-simulation/src/`. "The map file" is `plugins/hl2-map-extensions/maps/d1_trainstation_02_ext.jsonc`.

## Demo

`objectives load cfg/demo_campaign.json` plays a short story made with a map file of its own (done 2026-12-28):
docs/non-retail-features.md, "Demo". It must keep working when the format changes; its unit tests are
`demo_tests.rs`, its play is `plugins/hl2-map-extensions/demo/route.json`.

## Who owns what

One owner each, so that no two tasks solve the same thing:

- **Geometry** (2, 3, 4, 14) says where the surfaces of a wall, floor or ceiling are, and shapes the hole.
- **The window template** (6) says what fills the hole: shape, bars, panes, frame, motion.
- **Looks** (5, 13) say how a material appears: tint, opacity, gloss, glow.
- **Handles** (7) add only the handle.
- **Map styles** (15) own the layering: which of several values for one setting wins. The other tasks only add settings to it.
- **Sky and sun** (16, 17, 18) own what is outside: 16 what is drawn there, 17 the light that comes from it, 18 the small scenery in it.
- **The `prompt` command** (19) belongs to `hl2-debug`, not to this plugin. It uses only console commands.
- **Lamps** (8, 9, 11, 12) own light that changes: circuits, breaking, switches, effects.
- **Doors** (20) own what an open door adds to that light.
- **Buttons** are a retail feature of the core: "Brush buttons" in [retail-differences.md](retail-differences.md). Lamps only use them.

## Tasks

| ID | Task | Needs | Size | Status |
|---|---|---|---|---|
| 1 | Shared fixtures that look right on any wall | none | M | done |
| 2 | One opening geometry for outer walls; the left window takes the right one's design | none | L | done |
| 3 | The room side of an opening follows the room's wall | 2 | L | done |
| 4 | Room doors, stairwells, ladder hatches and outside stairs use the same geometry | 3 | M | done |
| 5 | One look for every material a file places | none | L | done |
| 6 | One window template | 2, 5 | L | done |
| 7 | Handles on doors and windows | 1, 6 | L | done |
| 8 | Lamp circuits: baked light that turns on and off | 1 | L | done |
| 9 | Lamps that break | 8 | M | done |
| 11 | Wall switches and buttons for circuits | 9, brush buttons | M | done (2026-12-22) |
| 12 | Lamp effects | 9, 11 | L | done (2026-12-23) |
| 13 | Looks on props, model doors and static props | 5 | L | done |
| 14 | Wavy rooms, curved floors and ceilings | 4 | L | done (2026-12-23) |
| 15 | Map styles and `map_ext reload [style]` | 16, 17 | M | done (2027-01-01) |
| 16 | The sky of a map file: 2D sky, sun disc, fog | none | M | done |
| 17 | Sunlight of a map file: the whole map relit | 8, 16 | XL | open: a style's own sun lights the map (2027-01-01); `color`, `brightness` and `spread` in its own units are left |
| 18 | Building in the 3D skybox | none | L | done (2026-12-23) |
| 19 | `prompt`: an agent carries out one request with console commands | none | L | done (2026-12-23) |
| 20 | Light that follows doors | 8 | L | done (2026-12-23) |
| 21 | NPC waypoints for what a file builds | none | XL | open: following the player up a ladder is not tested (2026-12-23) |
| 23 | New doors and rooms start from the building template, never from new measurements | none | M | open |
| 24 | An agent reads a part of a map file, not all of it | none | S | open |
| 25 | `use` in `styles`, `entities` and `brushes` | none | M | open |

Number 10 was the retail buttons, now only in [retail-differences.md](retail-differences.md). 17 and 20 both change the light bake, so do not work on them at the same time.

### Every task

- Follow [plugins.md](../plugins.md) "Rules". Core changes must make sense without this plugin.
- `map_ext reload` applies the change live and gives the same result as a full load.
- A file that does not use the new keys builds what it built before, except for the defaults a task changes on purpose: unmirrored fixtures (1), window frames that follow their wall (2) and handles (7). Unused features cost no frame time.
- Keys of a fixture (`circuit`, `health`, `off`, `effects`, `switch`, `look`) may be set in its descriptor or where it is placed. The placed one wins.
- Unknown or misspelt keys are errors that name the place.
- The key reference at the end of the map file and the `hl2-map-ext` skill are updated.

### 1. Shared fixtures that look right on any wall

- **Done (2026-12-22):** `tv.plasma` (with its light), `clock.wall` (with its hands), `thermometer`, `bench.sauna` and `table.plain` are in `kit/interiors.json`, `passage` in its own file, and `dome.bay` is `lamp.ceiling.dome.dim` beside the normal dome.
- **What later tasks build on:** x, y and z of a fixture go right, up and out of its surface on every wall. A part's `picture` is stretched over its front. A map file keeps only `entry.tile` and `door.square`; `ext/fixture_tests.rs` lists them with reasons and refuses others. Unknown keys are errors everywhere in a file.

### 2. One opening geometry for outer walls; the left window takes the right one's design

- **Done (2026-12-22):** A wall is two lines, front and back (`ext/wall/sides.rs`, DESIGN.md "Walls by two lines"): flat, slanted, convex, hollow and S-shaped fronts and backs in any mix, on any axis, along either tangent. The hole, its sides, the frame, the glass, their collision and the fit check come from them. A fixed window always follows its wall; `follow_profile` is gone. A building with a wall that is not flat is always carved. `square_arch` has the design of `bay_arch`.
- **Changed on purpose:** a `depth` left out is the middle of what fits, not of the facade's planes. The frame of an arched window must fit in the wall, and its trim is only as deep as the frame. A passage has no depth.
- **What later tasks build on:** `Wall::sides` takes a panel for each edge, so doors between rooms can keep the floor's panel on their sill. `Wall::stand` takes any area, so a sliding leaf can be checked over its whole way.
- **Left for 4:** a door between rooms still has its own box, and nothing solid fills the corners above an arch in the gap between two rooms.

### 3. The room side of an opening follows the room's wall

- **Done (2026-12-22):** The back line of an opening is the outline of the room behind it (`ext/lower/rounds.rs`), and the hole is cut through every wall piece it crosses (`walls`, `ext/building/outline.rs`), so `)))`, `)||` and `||)` all work for openings in a facade. `bay_room` has its three facets back. A facade's `thickness` no longer moves a room with an outline.
- **New key:** `profile_of` on a facade takes its front from a room of a building listed before it, as `bay_passage` does from `bay_room`. A wrong order is an error.
- **What later tasks build on:** `rounds::wall` gives the line of any room's wall on one side. `outline::walls` takes any convex volumes out of a room's sides.
- **Stays:** `arch_caps`, for arches in straight walls.

### 4. Room doors, stairwells, ladder hatches and outside stairs use the same geometry

- **Done (2026-12-22):** `Wall::sides` makes the sides of every opening in a wall, floor or ceiling. A door between two rooms stands in any wall, `)(`, `)||` or `||(`, and turns or slides there (`ext/building/doors.rs`). Steps outside a facade end on its curve (`ext/steps.rs`). A sliding leaf that would come out of a curved wall is an error. The station builds exactly what it built before, but for the texture of the round room's slanted walls, which was upside down.
- **Also changed:** an arch between two rooms has its corners closed and its trim as deep as its frame, as in a facade.
- **Limits:** a door leaf is flat, so a wall that runs aslant or is thin where it bends has no room for one; the error says by how much. A passage has no such limit.
- **What later tasks build on:** `Wall::solids` fills any outline from one side of a wall to the other. A stair hole in a room with an outline is still cut to the box around it, for 14.
- **Changed (2026-12-28):** The sides no longer follow the facade's axis, which made both lean the same way beside the middle of a curve, `)//)`. Where both faces curve they splay evenly, `)<)`; where one is straight they are square to it, `)=|` (`wall/splay.rs`, carried by `Hole`, so that solids, faces, frames and routes agree). All lines through an opening meet in one point, so the faces under an arch are flat.
- **Stay separate:** panes in a flat door leaf and the `cut` brush edit. They are holes in one flat box, not in a wall.

### 5. One look for every material a file places

- **Done (2026-12-22):** Wherever a file names a material it may be a look (DESIGN.md "Material looks"):

  ```jsonc
  { "base": "wood/wooddoor015a", "tint": [160, 60, 50], "opacity": 1, "gloss": 0.2, "glow": 0 }
  ```

  A key left out is as the material has it. Commands take `wood/wooddoor015a?tint=160,60,50&gloss=0.2`. The TV and the window glass have theirs in `kit/`; `glow` lists by side are gone, and `reflections` is for materials the file did not place.
- **Otherwise than decision D1:** there is no table of looks. A look is written into the material's name, so equal looks are one material and each place carries its own through files, live edits, batches and baked light. `World.reflections` stays as a table of strengths, which does not reach a look of the same material.
- **Light:** a colour is also that of the light handed on. What glows lights what is around, painted on a wall of the map too. What is seen through lets light in. `gloss` alone keeps the bake.
- **Refused, by the name of the place:** opacity below 1 on `cut`, `paint`, `repaint` and the walls, floors and ceilings of rooms, which have nothing behind them. On frosted glass opacity and glow are refused by the name of the material, and so is any look on water and moving two-layer effects.
- **Limits:** a colour painted live on an added brush reaches the light around it with the next load, as any other paint does. A glow on a brush spawned with `brush_spawn` lights nothing. An installed see-through material named by its path alone still stops light.
- **What later tasks build on:** `modkit_core::look` (`base`, `of`, `carry`) reads and writes such names, and `host/assets/look.rs` puts one on any material by name, so 13 can give one to a model's materials. `Edit::relights` says whether an edit needs a new bake.

### 6. One window template (done 2026-12-22)

- `kit/windows.json` holds the tilting windows and the fixed arch. Use `window.tilting.narrow` and `window.tilting.station` in place of the old sash ids. The station's four panes and the arches' shape and grid now live in their descriptors.
- `ext/window.rs` defines the frame, motion, casing and panes. `ext/contents.rs` applies the placement's size, glass, angle and motion settings. Arches are fixed. A grid or a list of panes can give individual panes their own glass and angle.
- `ext/bars.rs` builds frames for both fixed and moving windows and doors. `ext/placed.rs` builds all panes with `add_pane`.
- Grid overrides count from 1 at the bottom left as seen from the side that lists the opening. Entity numbers still count from 0 along increasing building x or y, bottom row first. On the station, `ent_fire bay_arch_0_glass_5 Break` breaks only the middle-left pane. Use `map_ext reload` to restore it.
- The map file's reference shows a 2 by 4 arch with one red pane. To tint a tilting window set its `glass` to the same descriptor.

### 7. Handles on doors and windows (done 2026-12-22, as models 2026-12-28)

- Since 2026-12-28 the handles are parts of the game's own door models, not boxes, and the painted doors have a grip over the painted one. Where the points below differ, `docs/map_ext.md` is right.

- Every leaf that turns or slides gets a handle by default, unless its picture already shows one (decision D2): a lever on hinged doors, a small handle on windows (room side only), a flush pull on sliding doors. A knob and a push bar can be chosen. It sits in the middle of the edge away from the hinge and points away from that edge. On a sliding leaf that is the edge opposite to the way it slides, which stays in reach when it is open.

  ```jsonc
  "handle": false
  "handle": { "fixture": "handle.lever", "at": 44, "inset": 2.6, "angle": 0, "sides": "both" }
  ```

  `at` runs along the edge from its bottom or left end, `inset` away from it, and `angle` 0 is at a right angle to it. A leaf's descriptor or a placed opening may set any of them.
- Handles are fixtures made of boxes in `kit/handles.json`, drawn as part of the leaf's own model. They move and are lit with it, are not solid, and do not change its travel. The installed game has no model of a door handle alone.
- Model doors take `"none"`, `"lever"` or `"push_bar"` through the installed hardware group. They reject placement settings.
- A picture’s `painted_handle` replaces its old `handle` key. It keeps the picture facing the right way and suppresses extra hardware on `door.hinged` and `door.square`.
- Tests cover four hinge edges and slide directions, paired leaves, unchanged collision, lighting, overrides and invalid placements. The packaged station kept the painted doors, the sash carried its handle and the sliding pull stayed on the exposed edge. A walking replay crossed the open doorway.

### 8. Lamp circuits: baked light that turns on and off (done 2026-12-22)

  ```jsonc
  "circuits": { "hall": { "on": true } }
  { "fixture": "lamp.wall.cage", "x": 182, "y": 80, "circuit": "hall" }
  ```

- `ent_fire hall_off Trigger` and `ent_fire hall_on Trigger` switch the walls, the props and the lamp's own model. The relays hold the state: the one that matches it is disabled. `off` names the unlit model; the shared domes and cages have it, the dim ones too.
- **Core:** a live swap carries light layers, renumbers their pages and composes new ones at the present values. A layer's number is a `u16`; `LightStyles` grows with the highest one in use. A named `light` that comes late is switched with its style.
- **Plugin:** `ext/circuits.rs` has the one list of a lamp's parts and what turns each on and off (`PARTS`), the relays and the state. A switched part is named `<circuit>.<lamp>_light` and so on. `ext/bake/layers.rs` bakes the layers; how it works is in [DESIGN.md](../DESIGN.md), "Light". `map_ext status` shows the layers, their faces and their memory.
- **State:** a swap leaves a circuit as it was switched, also when the file's `on` changed. `on` counts for a new circuit and after a full load.
- **Limits:** none of Source's (decision D6). Styles from 64 up belong to the extensions; those of the compiled map keep their numbers. Doors: see 20.
- **What later tasks build on:** 9 gives a lamp a style of its own; 11 triggers both relays, of which only the enabled one fires; 20 multiplies `LightStyles::value`, the one number per layer.
- Numbers are in [performance.md](../performance.md), "Lamp circuits".

### 9. Lamps that break (done 2026-12-22)

- `"health": 5` on a lamp, placed or in its descriptor, makes it breakable; without it, or with 0, it cannot break. A broken lamp stays dark, whatever its circuit does, and shows its `off` model, or nothing if it has none. Bullets count half, as on any `func_breakable`: 5 is two pistol shots. It needs a `prop_dynamic` model and a light; it may be in a circuit or in none.
- `ext/breaks.rs` puts an unseen `func_breakable` of glass around the model (its shape and one unit). `OnBreak` turns the lit parts off and kills them, kills the unlit model and shows the broken look (`Part::breaking`, `ext/circuits.rs`). `<lamp>_glass` is its name.
- Each such lamp has a style of its own, after those of the file's circuits, and gives no bounced light (decision D3).
- `map_ext reload` brings the glass and the killed parts back, and `circuits::settle` hides the broken look and puts the lamp in step with its circuit. A change that restores nothing (`push`, a brush edit) leaves a broken lamp broken.
- **Limit:** two buildings of one map with the same `building_id` and such a lamp in the same place are reported, and the second lamp does not break.
- **What later tasks build on:** `sparks` of 12 is one more output of the glass; a lamp with a `pattern` can take its own style the same way (`_lamp`).

### 11. Wall switches and buttons for circuits (done 2026-12-22)

  ```jsonc
  { "fixture": "switch.wall", "x": 40, "y": 48, "controls": ["hall"] }
  "switch": { "mode": "toggle", "delay": 0.5, "sound": 14, "locked": false }
  ```

- `switch.wall` and `button.wall` are fixtures made of boxes in `kit/switches.json`. Any fixture with a shape becomes one with `"switch": true` or its settings; the place overrides single settings of the descriptor. Refused: a loose prop, a lamp with `health` (the button would take its damage), and a switch without `controls`.
- `ext/switches.rs` puts an undrawn `func_button` around the fixture (its shape and one unit). `toggle` triggers both relays of each circuit, and the disabled one does nothing, so all switches of a circuit stay in step. `push` triggers the relay away from the circuit's start and a relay `<circuit>~back_<button>`, which triggers the way back after `delay`; each press of a switch cancels the ones that wait, so the last press counts, and a live reload does not lose them.
- **Core:** a live swap adds and removes a `func_button`, with its sounds.
- "Wired" means linked to its lamps; no cable is drawn. The rocker does not move. After a live change of a circuit's `on` the lamps stay as they were, so the first press of a push button may change nothing.

### 12. Lamp effects

- **Done (2026-12-23):** `effects` on a fixture or where it is placed, the placed one winning effect by effect (`ext/effects.rs`; DESIGN.md "Lamp effects of map files"). Test file `plugins/hl2-map-extensions/game-tests/effects/`.
- **Decided, for the owner:** a lamp with a `pattern` gives no bounced light (D3); effects in the 3D skybox are left out; on a map loaded with no sun or glow a halo is hidden by brushes alone.
- **Limits:** the beam has the station lamp's keys; in a lit room it is faint, as an additive beam is.

- **Do:** Optional `effects` on a lamp, all off by default, made of what retail lamps use: `beam` (light shaft, `point_spotlight`), `glow` (`env_sprite`), `halo` (`env_lightglow`), `sparks` on breaking (`env_spark`), `pattern` (flicker) and `cone` (light in a cone, `light_spot`). Each takes `true` or its settings: colour, brightness and size, length and width for `beam`, angles for `cone`, the pattern itself for `pattern`.
- **How:** The simulation has the first four but fills them only at map start, and the host loads their sprites only then (`load_map_sprites`, `host/effects/sprite_modes.rs`), so a live swap refuses them. Give each one spawn and removal path for both cases, load new sprites in a swap, add the classes and `light_spot` to `LIVE`, and stop drawing the beam of a removed spotlight. The bake learns the cone.
- **How:** Each effect joins the parts list of 8 with its own inputs (`LightOn`, `ShowSprite`). The halo has no on and off in Source, so it is removed or dimmed through `Color`. A lamp with a `pattern` needs its own layer from 8, as a breakable one does, with or without a circuit (D3 applies to it), and `light_dynamic` must follow a light style (`sim/dynamic_lights.rs`), or props would not flicker.
- **Note:** Source has no bloom for a single lamp. Its lamps use the glow and the halo, and the screen's bloom adds to them.
- **Done when:** a dome with `beam` matches the station's own at (-4319, -540, 161); effects go out with the switch and with breaking; adding, removing and changing the colour and size of each is live.

### 13. Looks on props, model doors and static props

- **Done (2026-12-22):** `look` on a descriptor or where it is placed, and `look_static_props` for the map's own (DESIGN.md "Looks of models"). All four keys work on both.
- **Limits:** baked light and shadows take a looked model as it was, gibs have no look, and a model cannot be refused for a material that cannot show a key (refracting ones have no opacity or glow; the loader says so).
- **Draws** (d1_trainstation_02, 960 x 540, M1 Pro, bins per frame, plain to looked): armchair view 476.5 to 477.5, door view 633.6 to 635.6, poplar view 183 to 185; sorted draws unchanged.

- **Do:** `look` on any descriptor that names a model (furniture, model doors, window frames, lamps), or where it is placed: tint and opacity first, which the entities already support, then gloss and glow. The same for the map's own static props, chosen by model and position as `remove_static_props` does.
- **Done when:** one of two equal armchairs and one of two equal model doors is tinted, glossy or glowing alone, live and after a load; one tree of the map is recoloured; draws are recorded before and after.

### 14. Wavy rooms, curved floors and ceilings

- **Done (2026-12-23):** An `outline` may bend both ways (split into convex parts, `ext/building/footprint.rs`). Floors, ceilings and walls take a `profile` (`ext/profile.rs`, `ext/building/lining.rs`), which stands into the room off its box. Test file `plugins/hl2-map-extensions/game-tests/curved/`.
- **Walked (2026-12-23):** the game's player movement crosses the wavy floor and climbs the test file's stairs (`curve_tests.rs`). Its stairs start 8 units from a wall, too near to step on from the floor in front; the walk starts on the third step. Climbing its ladder in a game is **not tested**: the test harness cannot hold a movement key.
- **Limits:** a wall with an outline does not curve with height. Stairs need their floors level where they start and end; this is not checked. As before, the gap between storeys behind a stairwell or hatch side has a face but no solid.

### 15. Map styles and `map_ext reload [style]`

- A map file lists other looks of its map. What it has at its top level is the look without a style, called `default` in commands:

  ```jsonc
  { "game": "hl2", "map": "d1_trainstation_02",
    "styles": [
      { "style": "night",
        "skybox": "...", "sun": {},                                   // 16, 17
        "materials": { "plaster/plasterwall034a": "plaster/plasterwall030a" },
        "reflections": { "maps/d1_trainstation_02/concrete/concretefloor019a_-2790_-988_73": 0 } } ] }
  ```

- **Done:** everything below with its sky, sun disc and fog (16) on 2026-12-22, and the light of its sun (17) on 2027-01-01.
- **Which value wins:** a style says only what differs; its keys go over those at the top level, one by one. `null` takes a value back to the installed map's. Several files for one map may each have a part of a style, not the same key.
- **Decorate:** a style may hold what a map file holds; it is added after the files' own and uses the descriptors of its file.
- **Commands:** `map_ext reload [style]` and `map_ext load <file|folder> [style]` show that style, or none. A map change, a push and a brush edit keep the one in use. A name that no file has, or a material that is not installed, is an error and the running map stays. `map_ext status` names the style and the files that have it.
- **`materials`**, in a style or at the top level, replaces a material on the world, overlays, brush entities and what the files build, and takes along the variants the map compiler made of it for reflections and blends. A replacement may be a look of 5. Texture coordinates stay, as with a painted side. `reflections` are by exact name: a variant the map has for one place is named itself.
- `ext/styles.rs` reads and layers them; `Library::apply` adds a style's things after the map files and puts reflections and materials on last, so no light is baked again for them.
- **Core:** a live swap may change the materials of the map's own brush entities (`host/gameplay/world_swap.rs`, `repaint_own`), without the word style.
- **Limits:** baked light keeps the colour and glow of the old material. While materials are replaced, a brush edit builds the map again instead of changing one brush, and `brush_lift` refuses a side that shows a replacement. A brush that a style added or changed is changed in the map file, not by `brush_*`.

### 16. The sky of a map file: 2D sky, sun disc, fog

Done 2026-12-22. Keys at the top level of a map file and in its styles; all of them change live, without a new light bake:

  ```jsonc
  "skybox": "sky_day01_09_hdr",
  "sun": { "position": [165, 35],                                   // way the light goes and height, degrees
           "disc": { "material": "sprites/light_glow02_add_noz", "color": [237, 218, 143], "size": 8, "brightness": 0.7,
                     "glare": { "material": "...", "color": [255, 230, 180], "size": 24 } } },
  "fog": { "color": [223, 216, 173], "start": 512, "end": 20000, "density": 1, "sky": { "end": 20000 } }
  ```

- **2D sky:** the name of an installed sky (six materials, `skybox/<name>rt` and so on), or the path of one material for all six sides.
- **Sun disc:** `disc` is the map's `env_sun`, with its second sprite as `glare`; `false` takes either out, and a map without a sun gets one from `disc`. `position` moves the disc and the light. `disc.position` moves the disc alone, because maps set the two apart: the station's disc stands 25 degrees high and its light comes from 35. It stays an optional key (owner, 2027-01-01); without it the disc stands at `position`. Its colour is scaled to full strength when drawn, so a dark colour does not dim it; `brightness` does.
- **Fog:** the world's and, as `fog.sky`, the 3D skybox's. `color2` is what it is looking the other way, as many maps have it; `color` alone is that all round. `false` takes it out.
- **Shadows** of moving things that the sun's light reaches fall away from `position`, in its height too; none is flatter than 15 degrees. All others keep the map's own way (80 degrees steep on the station), indoors and in the shade of buildings: F3. `shadows: true` in `sun` gives the same without moving it. A map without `shadow_control` keeps shadows straight down, and the console says so.
- **Layers:** the installed map, then its files, then the style, key by key inside `{ }` too; `null` takes a key back to the map's.
- **Command:** `map_ext style` prints the running map's sky, sun and fog as these keys. Loaded as printed they change nothing.
- **How:** `ext/outdoors.rs` rewrites the map's own entities, so a load needs nothing more. A live swap carries changed `env_sun`, `env_fog_controller`, `sky_camera`, `shadow_control` and sky name (`host/world_swap/outdoors.rs`); what inputs made of them in play (`TurnOff`, a colour, a fog change) stays where the map says the same as before.
- **Limits:** reflections keep showing the old sky, since the map's cubemaps are pictures made for it. The first sun of a map that had none loads the map again in place, since what hides it is built at load. The far clip distance of a map with fog (`farz`) stays.

### 17. Sunlight of a map file: the whole map relit

- **Built (2027-01-01, E2).** A style whose `sun.position` is more than a degree from the map's own light has all steady light
  made from nothing from there: every face, those of the 3D skybox too, and the samples that light characters and
  props. `light` scales the sun, `sky_light` the sky. How: DESIGN.md "The light of a style that moves the sun".
  Times, memory and sizes: [performance.md](../performance.md) "The night's light from nothing".
  - **The fixes the trial asked for.** (1) The night's moon shines from 23.5 degrees, where its disc stands. (2) A
    recorded lit face goes out when the style replaces its material or removes its entity; no colour is asked.
    (3) The 21 stand-in lamps are out of the map file, four teal street spots are turned down, and a faint sky
    light keeps the plaza readable in the station's shadow.
  - **The offset of one texel suspected in `Patch::stay`:** it was there, and the one that crashed with the draft
    and was fixed with it. Every caller now passes the first texel itself, so nothing is added or taken off on the way.
  - **The dark lobby:** two lamps there have `_distance`, which the compiler applies to models only. The bake cut faces off too.
  - **Could a load skip the light of what comes before the style's files?** For the compiled light: it does, none of it
    is made for the night. For the map's own files: no. They are part of the night, so their faces need its light. One
    bake for the map and its files together would save at most 6.5 of 15 s (map 4.2, own files 6.5, style 4.4; draft
    0.8, 0.5 and 0.7 s), and then every edit would make all of it anew. They stay apart. Estimated from the steps, not built.
  - **Left:** `color`, `brightness` and `spread` of the sun in the units of `light_environment` (`light` and `sky_light` scale
    the map's); maps with baked vertex light (`.vhv`; the station has none); a sunset with long shadows; other maps.
    None of these is tested. A draft has no shadows of what the files build on the map's own faces, by day or night.
- What follows is the way there, kept for what it measured.

- **Third trial (2027-01-01), light from nothing: it works. Recommended: go, with the fixes below first. The owner
  decides.** The compiled light of every face of `d1_trainstation_02` is thrown away and made anew from the compiler's own
  record: sun or moon, sky, the map's lamps and lit faces, the style's lamps, bounced light. Faces only. The default style
  would go on keeping the compiled light bit for bit. The code is not in the game.
  - **By day, with the installed sun:** the same place to the eye at all seven views. Median of new to compiled light:
    plaza, its walls, street and entrance corridor 1.01, swings 1.02, hall 0.90, lobby 0.83. Shadows of the hall's
    window bars are crisper than the compiler's. Single points differ more, most of all in the lobby, where a tenth
    has a quarter of its light or less. The lobby has no picture and the cause is not known: look there first in E2.
  - **At night:** no shadow of the old sun is left at the views (the wall corner at `-2535 -4867 0`, the band under the
    arcade at `-1637 -1891 0`, the stripes on the plaza). Walls that face the moon are lit by it, and lamps in the hall
    burn undimmed. So do the map's own spotlights outdoors: the street at `-2535 -4867 0` is clearly brighter and more
    teal than now, which the owner should judge on the sheet. Characters stay as dark as before on ground the moon lights, since they still have the old light.
  - **Not shown by a picture:** that shadows in the light and those of moving things point the same way. Both take the
    yaw of `sun.position`, but the spawned citizen's shadow cannot be made out.
  - **Two rules of the compiler were missing.** Window panes of brush entities lie on the sky brush behind them and
    must not keep the sky out; that had made the hall a third too dark. `_minlight` of a brush entity is the least
    light of its faces (Source SDK `utils/vrad/radial.cpp`); without it the poster that the Combine screens film was nearly black.
  - **Cost:** 38 s beside the game for a night, 0.04 s once kept, 15 MB on disk, 0.4 to 0.5 GB more memory at the peak of
    default and night after each other with nothing kept
    ([performance.md](../performance.md), "Light of a style from nothing").
- **Fixes first, before it is turned on for the night (all done, see above):**
  1. *How high the moon's light stands: decided (owner, 2027-01-01, corrected the same day).* The light always comes from
     where the disc (`env_sun`) stands, for the sun and the moon: 23.5 degrees at night, not 35. One `position` places
     disc, light and the shadows of moving things. `disc.position` stays as an optional key that moves the disc alone,
     for maps set up as the installed station is (disc 25, light 35); the night does not use it. Known effect: at 23.5
     degrees the station shades the plaza and the moon reaches 6% of its ground, against 40% from 35 and 43% for the
     day's sun. The third column of the night sheet shows the light from 35.
  2. *Which lit faces are daylight.* 1,889 of the 1,907 recorded ones are window panes that glow with the day. The trial
     puts them out by their colour, which holds for this map alone. A rule is needed, for example that a lit face
     whose material the style replaces shines as the new one does.
  3. *The style's stand-in lamps.* 21 lamps of the night give the map's own back what the dimming took. Those burn in full
     now, so the trial leaves out a lamp within 48 units of one. They should go from the map file.
- **What was left after that for E2:**
  - Light of moving things and static props: 15,428 light samples in 3,715 leaves, plus the sun, panes and lamps in the
    record. The bake can make a sample already. This map has no baked vertex light for its 299 props, so they
    follow the samples and the record; a map that has it (`.vhv`) needs new code. Estimated, not measured: a few seconds.
  - The 3D skybox's faces: 10 surfaces, 147 triangles, left out by the bake today.
  - Kept light: its key has to hold the moon and its strength. Today's edits in a style assume the compiled light below
    and light only what they reach; over light from nothing that is **not tested**.
  - Switched lamps and light through doors over the new steady light: **not tested**.
  - Time: 28 of the 38 s are the last 256 looks of each texel; fewer where the light is even would save most of it.
- **First trial (2026-12-23), another way: stopped, not built.** On `d1_trainstation_02` (4944 faces, 589933 texels) taking the computed installed sun and sky off every face and adding them again, or a moved sun (pitch 35, yaw 200), takes 5.5 to 6.6 s beside the game (direct light and 64 looks at the sky; no bounced light; memory not measured). The time is well within the minute. The pictures are not right: with the installed sun and sky removed, walls show black columns and patches, because the computed light is more than the compiler's there, and they stay as dark and blue patches under the moved sun. So the present way cannot be taken off what the compiler made, and the installed values only give the installed picture because nothing changes.
- **Second round (2026-12-23): two attempts, both failed; open.** Painted alone, the computed
  installed sun looks like the installed wall, except for large shadows the installed light does
  not have. (1) *A missing part of the compiler's rule:* a sky look goes on in the 3D skybox
  (Source SDK `utils/vrad/trace.cpp`). Built and kept, with a test; on the station it changes
  little (texels where the computed sun and sky exceed the installed light: 35187 to 35032 of
  523183). (2) *Another shape for props:* their triangles as drawn instead of the collision
  hulls. All triangles: that count falls to 25345, but a wall the installed light has in the
  sun is all in shadow. Without `$alphatest` and `$translucent` meshes: 38446, worse than the
  hulls. A whole-wall shadow lowers the count, so the count alone does not decide; the pictures
  do. Without any prop shadow one false shadow on the hotel wall stays, so brushes or terrain
  cause part of it. What casts it is not known.
- Static props (`.vhv` colours), the leaf samples and world lights that light characters, the disk cache and clean-up were not started.

- **Do:** `sun` also takes `color`, `brightness` and `spread`, and `sky_light` a colour and brightness for the light of the open sky. The light of the whole map follows them and `position`: walls, ground, static props, props and characters.

  ```jsonc
  "sun": { "position": [165, 12], "color": [255, 150, 90], "brightness": 500, "spread": 0.5 },
  "sky_light": { "color": [90, 110, 160], "brightness": 60 }
  ```

  They are the keys of `light_environment` in its own units, so the installed map's values can be written down as they are.
- **Cause:** The sun and the sky's light are in the lightmaps, in the light of static props and in the samples that light moving things. The bake reads both from the compiler's record (`lights::all`, `ext/bake/lights.rs`) and relights only what lies near a change (`ext/bake/relight.rs`).
- **How:** All light of the style from nothing, as in the third trial: from the compiler's record as installed, with the style's sun in place of the map's, then the style's lamps and the bounced light, for every face, static prop and sample. Nothing is taken off the compiler's light: that failed twice. Lamps of 8 keep layers of their own. `default` is never baked this way.
- **First, as a trial:** done, the third trial above.
- **Time:** It runs beside the game on the free cores, and the map changes in one step at the end, with no more than the hitch of a reload today.
- **Kept on disk (decision D5):** the finished light of a style lies in the user's cache folder, one file for each map and style, so the second time only reads it. The files of several styles stay side by side: with `sunset` and `night` both baked, going from one to the other bakes nothing, and changing or removing one leaves the other's file alone. The file names what it was made from: the map, `sun`, `sky_light`, and whatever in the map files and the style changes the light (shapes, lamps, materials). If any of that differs, it is baked again and the new file takes the place of the old one. A new 2D sky, sun disc or fog alone keeps it, since none of them gives light.
- **Clean-up:** at each load and reload, beside the game, files are deleted whose style or map is gone, that an older version of the bake made, or that were not used for 30 days. Above a size limit the longest unused go first. The plugin deletes only files it made, and never the one in use. `map_ext status` shows the number and size.
- **Limits:** the sun does not move while playing; a style is one time of day. Reflections stay those of the installed map. The station's lamps burn in every style, unless they are in a circuit (8).
- **Done when:** the installed values give the installed picture; a low sun throws long shadows in the right direction, indoors through windows too; a character is lit like the wall beside them; brush edits made in that style match it; going back to `default` restores the installed light exactly; with `sunset` and `night` baked, going back and forth bakes nothing; changing the sun of `night` twice bakes only `night` and leaves one file for it, and removing `night` deletes only its file; changing only the 2D sky bakes nothing; time, memory and cache size are recorded.

### 18. Building in the 3D skybox

- **Done (2026-12-23):** `"in": "sky"` on buildings, brush edits, static prop entries and the new `models` list; `brush_* look` acts on the skybox (DESIGN.md "Building in the 3D skybox").
- **Checked in the game (2026-12-23, `game-tests/skybox`):** a tower in the station's skybox from two places, `brush_info look` on it, a style that adds a second one and takes it away again, and `map_ext clear`. The game reports a skybox prop removed; which silhouette goes was not confirmed by eye.
- **Limits:** a brush command given by six numbers means the map; circuit lamps there stay lit; panes and leaves lose entity render keys (tint and opacity of a look written into the material stay).

- **Do:** Buildings, brush edits, fixtures and models in the 3D skybox with the same keys as in the map: `"in": "sky"` on a building, a `brushes` entry or a model. Coordinates and sizes are those seen from the map; the plugin makes them smaller by the scale of the map's `sky_camera` (16 on the station) and puts them there. `remove_static_props` takes props of the skybox out. It works in map files and in styles.
- **How:** What is built there is marked as background in faces, overlays, models and entities. Today everything the plugin makes is marked as map, and carving and the overlays skip the skybox (`ext/angled.rs`, `ext/overlays.rs`). A swap clears the list of background entities for what it adds (`read_models`, `host/world_swap/build.rs`). Thickness, texture repeat and lamp reach shrink with it.
- **Rules:** Nothing in it is solid, can be used or takes damage: doors there do not open, and glass is one pane. A map without a 3D skybox gives an error.
- **Commands:** the `brush_*` commands take the skybox when the crosshair is on it, and say so.
- **Not here:** the 3D skybox of another map. A map without one cannot get one, since its compiled visibility has no place for it.
- **Done when:** a tower added to the station's skybox stands where its map coordinates say, seen from two places; it has the light and the fog of its neighbours; it is never drawn in the map itself; an added and a removed one work live and equal a load.

### 19. `prompt`: an agent carries out one request with console commands

- **Done (2026-12-23):** `plugins/hl2-debug` (DESIGN.md "One request to an agent"). A second
  tool, `look`, shows the snapshot's pictures. Three more, `files`, `read_file` and
  `edit_file`, reach the running map's extension files and nothing else (owner, 2026-12-23,
  replacing D4's "no access to files"). Since 2026-12-28 also the catalogs in `kit/`, which it may add to, and
  [prompt-backlog.md](prompt-backlog.md), for faults no map edit fixes.
- **Tested (owner, 2026-12-23):** with Claude. The request starts only from the local console
  or a bound key, on purpose, so no script can run this check. Windows **not tested**. No
  console command hangs a lit lamp on a wall; an agent can add one with `edit_file` in the
  map file, which was not tried.

- **Do:** `prompt make this wall brick and add a lamp over the door` starts a short session of an installed command line agent, which does it with console commands in the running game, answers in the console and ends. Optional: without a chosen agent the command prints how to set one up.
- **Possible:** yes. Claude Code (`claude -p`) and OpenCode (`opencode run`) run one request without a window. Claude Code takes limits on its tools as arguments; how to limit those of OpenCode is to be tried. Codex and Antigravity were not looked at. What is needed in the game exists: `agent_rcon`, the snapshot of `say` (what is under the crosshair, the view, the entities), `agent_status`, and answers through `say`.
- **How:**
  1. `prompt` takes the same snapshot as `say`, so "this" and "here" mean what the player looks at.
  2. It starts the agent beside the game with a short fixed instruction, the folder of the snapshot and the list of commands. The text is passed as one argument, never through a shell.
  3. The agent has one tool: a helper that sends a console command and returns its answer. It reads the answer and corrects its own mistakes.
  4. The status line shows that it works, and its last answer comes as `say`.
- **Commands:** `prompt <text>`, `prompt_cancel`, and `prompt_agent <none|claude|opencode>` (stored, `none` by default). One at a time; closing the game ends it. Limits on time (two minutes) and on the number of commands are settings.
- **What it may run:** every console command, cheats such as weapons and spawning included (decision D4), but for a short list kept in one table in `hl2-debug`: `quit`, `exec`, `bind`, `alias`, anything about RCON, and `prompt` itself. These end the game, outlast the request or get around the list. A cheat still needs `sv_cheats 1`, which the agent may set and then says so. It has no access to files, the shell or the web.
- **Who may start it:** only a person at the local console or a key they bound. From RCON, a config file or map logic it is refused, since it starts a program that costs money.
- **Undo:** the answer says how many `brush_undo` steps take the changes back.
- **Skill:** a separate `hl2-prompt`, not a part of `hl2-session`. That one is a long conversation that the agent leads and may change the code; this one is set up once and then runs without it. The skill finds the installed agents, tries one harmless request, sets `prompt_agent` and explains the limits. The fixed instruction and the list of commands lie beside it, and `hl2-session` links to them for the commands both use.
- **Rules:** Sign-in stays with the agent's own program; no key is stored or logged. README names the agents as optional programs. The skill and the command say that the text and the snapshot, picture included, go to the agent's provider.
- **Done when:** on the station the request above works from the console and from a bound key; text with quotes, `;` and `$(...)` arrives as text; a command that is not allowed is refused and the agent is told; `prompt_cancel`, the time limit and closing the game leave no process behind; without an agent the game starts, runs and costs as before; Windows is tried or marked **not tested**.

### 20. Light that follows doors

- **Do:** A closed door keeps light out and an open one lets it through, direct and bounced, for lamps that burn all the time and for those of a circuit. The baked light changes as the door moves.
- **How:** Light adds up, so no combination is baked, only its parts. The base is baked with every door closed. Each door adds a layer with what comes through it when it is open, one for each circuit that shines through it and one for all other light, the sky's and the sun's too. A layer counts as much as its lamps burn times how far its door is open. A layer covers only the faces it reaches.
- **Light through two doors in a row** needs a layer for the pair. Bake one only where it is bright enough to see; below that it is left out, and `map_ext status` says how many were.
- **Bounced light:** it adds up too, so the lamps of a circuit could keep theirs in their own layer. D3 took it away because it went through closed doors. Ask the owner again when this works.
- **Props and characters** stand in the same light as the walls: the samples they take it from get the same layers.
- **Which doors:** those a map file adds that let no light through. An open window changes nothing, as its glass lets light through when closed. The doors of the installed map come later, if at all: their light was compiled as if they were not there.
- **Not as in Source:** its compiler ignores doors, and its three layers on a face do not hold here (D6). A map without such doors costs nothing more and looks as before.
- **Approximate:** a half open door dims the whole patch of light and does not narrow it.
- **First, as a trial:** two rooms, one lamp and one door. Record the bake time, the memory, and the time of the frames while the door moves. Go on only if a moving door causes no visible hitch.
- **Done when:** behind a closed door the room equals a bake without that lamp, and with the door open one without the door; two lamps and two doors in any state equal a full bake of that state, but for light through both doors; a character in the doorway follows the walls; it holds live, after a load and after a saved game; the numbers of the trial are recorded for the station.

**Status (2026-12-22).** Opaque brush and model doors (`door.plain`) change the light on walls, floors, the map’s own faces and fixed props. Glazed doors do too (2026-12-24), letting light through their panes while closed.

- See the door section under "Light" in [DESIGN.md](../DESIGN.md) and the two-room and station trials in [performance.md](../performance.md), "Light that follows doors".
- **Characters and loose props (2026-12-23):** every added room now has light samples of its own (every 64 units, at heights 40 and 88), with the same layers as its walls. A model standing in a room, or within 16 units of it, takes its light from them; everything else reads the map's samples as before. Checked in the game (`game-tests/doorlight`): a character and a crate behind a door are black while it is shut and lit while it is open.
- **Found on the way:** characters and props in a building with no facade were not drawn at all, as the visibility data culled them. Such a building now opens its bounds, as one with a facade does.
- **Choice to confirm:** a doorway's outdoor side keeps the map's samples, and the installed map's own samples are never changed.
- **Bounced light of circuits, for the owner (D3):** closed doors hold bounced light back now, so a circuit's lamps could bounce again, in their own layers. Left as D3 decided.
- **Not tested:** a saved game, as there is no save system yet. What a layer needs is in the map's entities and the doors' positions.
- **Not measured:** the frame time of reading the samples. Without a map file there are none.
- **Limits:** three doors in a row have no layer. In a scripted replay the light stays as at the load. A circuit's `light_dynamic` still reaches models through walls and doors.

### 21. NPC waypoints for what a file builds

- **Do:** NPCs walk through every room, door, staircase and ladder a file builds, out to the outdoors and on into the map's own routes, with no waypoints written by hand. The retail limits that stand in the way are lifted while the plugin is on (owner, 2026-12-23): the number of waypoints, and who may climb a ladder.
- **Now:** NPCs route over the map's node graph (`maps/graphs/<map>.ain`), and nothing adds nodes for built space. Seen in `d1_trainstation_02_ext`: an added `npc_barney` in the round room takes a follow goal and finds no path (`SCHED_FOLLOWER_RUN/TASK_GET_PATH_TO_TARGET`).
- **How:**
  1. First confirm that missing nodes are why that Barney stands still, and not the node search, the hull or the door.
  2. Sample the floors of the final geometry rather than each kind of room, so custom brushes, partitions, wavy walls and placed models count too. Keep the points where the hull stands.
  3. Add points on both sides of every door and opening, and at the foot, landings and head of every stair and ladder.
  4. Link points by moving the hull between them, as the engine links a map's hand-placed nodes (Source SDK `game/server/ai_networkmanager.cpp`). Doors count as passable where NPCs open them.
  5. Join them to the outdoors: points on the built ground and stairs outside every entrance, linked to each other and to the map's own nodes within reach, so routes run from any room to any old node.
  6. Do it on the worker of the live swap. A change to a wall or door relinks only what it touches; `map_ext clear` leaves the map's own graph as it was.
- **Limits to lift:** core keeps retail behavior unless a plugin asks, through contracts that name no plugin.
  - Waypoints: the route search refuses a graph over 1500 nodes (`npc/graph.rs`). Added nodes get their own allowance; the reader of the installed file keeps its limit. Measure search time with several thousand nodes and many NPCs.
  - Ladders: only `npc_fastzombie` can climb (`MoveCaps::for_class`). Let the plugin grant it to other NPCs. Check which models have climb animations; what one without them does is the owner's choice.
- **Also:** `map_ext status` says how many nodes and links were added and names the rooms no route reaches. A console command or `map_dump` shows nodes and links for checking.
**Status (2026-12-23): NPCs walk through what a file builds, and climbers go up its ladders.**

- On the station, the added Barney follows the player from the round room through the new rooms and down the stairs to the street entrance and on along the street. Sent by a `scripted_sequence`, he also walks from the street into the round room. After a live reload that moves a door, routes go through its new place (`game-tests/nav`).
- **Ladders:** a built ladder is three climb nodes (foot, head, landing). `npc_fastzombie` climbs it with its own animations. People (`PEOPLE` in the plugin's `ladder_climb.rs`) climb it with the game's (owner, 2026-12-23): the climbing quarter of Alyx's `ladderwork_climb` (`models/alyx_animations.mdl`), looped, reversed to go down, put on their skeletons by bone name and leant in onto the rungs. In a game Barney, a male and a female citizen and a fast zombie sent by a `scripted_sequence` go up a built ladder, and Barney comes down it (`game-tests/ladder`, `game-tests/ladder-people`; the citizens were watched once from files not kept).
  - Limits: no mounting or dismounting animation, so the character changes pose at once at both ends; hands and feet are not fitted to the rungs; going down is the same motion backwards. Characters that are not people do not climb, except the fast zombie, whose hands stop short of the rungs. People created while the map runs (`npc_create`, `npc_maker`) do not climb: the capability is given at map load. A live change that does not load the map again gives a new ladder no climbers.
  - Not chosen: `ladderwork_descend` (slides more than it climbs) and `vortigaunt_anims.mdl`'s `ep2_climb_ladder` (another skeleton: 5 bones in common). Counter-Strike: Source's models have no climb sequences.
- **Seen with:** `map_ext status` counts the added nodes and links and names the rooms no walking route reaches; on the station that is the attic (ladder only). `map_ext nav [radius]` lists the nodes around you and their links; there is no drawing of them.
- **Not done:** a reload links everything anew, not only what changed.
- **Chosen:** links are made in the movement tick, a few at a time, not on the swap's worker, as they need the game's physics. On the station that is 47 ms spread over 179 ticks (0.26 ms mean, 0.88 ms worst); until then routes use what is linked so far. A route that neither starts nor ends near an added node uses the map's graph alone. Added links are tried with the human hull and offered to hulls no larger.
- **Found on the way:** an NPC in added space was out of the visibility data's sight, as drawing was in item 20. Fixed for both.
- **Seen, not looked into:** when other NPCs are about, Barney leaves off following to fight or take cover, as he would in retail.
- **Not tested:** other maps, many NPCs on a large added graph, and a saved game.

- **Done when:** on the station, Barney follows the player from the round room through its doors, up the stairs and a ladder, out to the street and back; an NPC outside walks into the rooms; the map's own routes and scripted scenes behave as before; with no map file, routes and frame time are as now; a reload that moves a door or wall updates routes without loading the map.

### 22. Furniture NPCs use (done 2026-12-23)

- A fixture's `seats` are hints the game's actbusy uses; the spot is where a character stands
  before sitting back, clear of the furniture by the human hull. `seat_name` and `seat_group`
  name them per placement. Check: `game-tests/furniture`.
- The station: a citizen presses the plasma TV on (`hl2rs_press`, the game's button gesture over
  idle), watches from the couch, gets up and presses it off; others sit in the sauna and attic.
- Not done: NPCs using wall switches, stoves or bathtubs.

### 23. New doors and rooms start from the building template, never from new measurements

- **Do:** a door, window or room anywhere on a map takes its numbers from `map_ext template`. The agent asks once, edits the file and checks it once; it does not read brushes, measure walls or guess from pictures. The saving is the tool calls and work of measuring, which is more than any shorter text saves (owner, 2027-01-01).
- **Now:** the template of `d1_trainstation_02` is there (`plugins/hl2-map-extensions/map-templates/hl2/d1_trainstation_02.json`, in git): 169 buildings, 237 facades, 892 windows and 54 doors with their places and sizes. 42 of the windows and 35 of the doors are marked likely. All six of the map's hinged door entities are in it. It is not always used: for the basement under the station the agent asked it once, then wrote a program of its own to read the brushes around.
- **Done (2027-01-01):** the loader refuses a facade with numbers of its own on a map that has a template; the station and demo files name their walls and painted windows from it. What is confirmed, corrected or added goes to `<map>.measured.json` (`map_ext template confirm|add|note`, `map_ext wall`) and outlives the generator.
- **What it lacks, each a reason to measure again:**
  - Space under the ground, and the brushes that stand in the way of a new room.
  - From a shell, the rooms and openings that the map file has already built.
  - 83 facades have a picture that is named as not measured.
- **How:** close these gaps in the generator.
- **Done when:** a door with a room behind it, asked for on three facades no file uses yet, far from each other, takes for each one template call, one edit and one check, with no measuring command (`map_ext wall`, `brush_find`, `brush_look`, `map_dump`, a program of its own), and fits at the first try.

### 24. An agent reads a part of a map file, not all of it

- **Now:** `read_file` of the `prompt` agent gives whole files. The station's map file is 73 KB, the key reference 35 KB and the guide 19 KB.
- **Do:** an outline (ids and openings; about 5 KB for the station), then one building, room, style or entry of the reference by its id. `edit_file` stays as it is.
- **Where to look:** `ext/offered.rs`, `read_file` in `plugins/hl2-debug/src/prompt/mcp.rs`.
- **Done when:** a lamp is moved in one room by a live `prompt` request that reads the outline and that room alone.

### 25. `use` in `styles`, `entities` and `brushes`

- **Now:** only descriptors inherit from `"templates"` (`ext/variants.rs`).
- **Do:** the same `use` for entries of these three lists. The night style repeats its pipes and the parts of its lamps, at most 8 KB of 19 KB. Not for rooms and buildings: they repeat about 0.2 KB of 13 KB.
- **Done when:** the night style is written with it and builds exactly what it built before, and an unknown name or a cycle is an error that names the place.

## Found at night (2027-01-01)

What the night style of the station showed. Each item is one piece of work.

| ID | Item | Status |
|---|---|---|
| A1 | The 3D skybox (the Citadel, the far buildings) was gone after a live swap of the style | done: a rebuilt draw of it was hidden by where the player stands |
| A2 | The map's own `npc_breen` coming back loaded the map again | done: NPCs of the map come back live with their own model; also `ambient_generic`, `env_smokestack`, `trigger_multiple`, a moved player start, and water that was there before. Water that is new still loads the map |
| A3 | Ropes kept the light of the style before | done |
| B1 | Night lamps were too bright on models: walls got them dimmed with the daylight, models in full | done: the light is dimmed between the base file's bake and the style's, the map's own lamps alike for walls and models; models get a spot's light as the walls do; static props took what floors and walls hand on from the light as compiled, never dimmed, and now take it from the map's samples; grass takes the light of the style it is loaded with |
| B2 | Lamp strengths in the map file made up for B1 | done: set again, with a faint light under each plaza lamp for what its cone leaves black. Detail grass gets no light of lamps, only the tint: it stays dark in their pools |
| B3 | Black doors at night | done, the `noexit` doors last: F1. Three causes are fixed. Doors and boards of brushes were no walls to the bake, so a style's lamps never lit them (the door at `64 46 2`). The map's light samples had no lamp light handed on by floors and walls, which is all that a door with its middle inside a wall gets (the `noexit` doors of the station) |
| B4 | Wires flicker from afar | done. The guess was wrong: it was worst without MSAA, where a wire under a pixel wide broke into dots that moved with the eye; x4 wavered a little. Each pixel now gets the part the wire covers. Ropes whose material has no `_back` (`cable/rope`, chains) are as before |
| B5 | Rough edges of light on the cobbles (`-2535 -4867 0`, `-1637 -1891 0`) | done: without the night lamps there were none, so the lamps made them. Their light was cut 512 units away and where it was faint beside the undimmed day. What is left is the old sun's: the lit corner of the wall at the first place, the light band under the arcade at the second. That is E |
| C | The tint of the debug drone only darkened and also tinted its glow | done: `color` is twice the colour times the stock textures, `glow` (the one word for it) shows as given, and the drawn eye with `eye` and `eye_size` is removed |
| D1 | The first night swap took 84.7 s beside the game, nearly all of it the bake | done: 7.9 s, and the default's first bake 7.7 s instead of 23.3 s ([performance.md](../performance.md)) |
| D2 | Every swap read the map and built both versions | done: the version on screen is kept (23 to 33 MB), so an unchanged reload takes 0.04 s instead of 0.4 to 0.6 s, one edited object 0.2 s instead of 0.4 s once its light is baked (7.4 s the first time, as before), a style 0.3 to 0.45 s instead of 0.9 s ([performance.md](../performance.md)) |
| D3-D5 | The bake was kept in memory only, four of them, and the oldest went even if it was just used. A map load bakes before it goes on, so a first load of the night bakes the default and then the night | D3 done: the light of a map file and of each style is kept on disk, side by side, and read in 0.1 to 0.3 s; what changes no light (an NPC, a comment) bakes nothing, a moved model only models, and a moved lamp or brush what it reaches: in the game 3 s in the default (was 8) and 7 s at night, which bakes two files (was 15), 9 to 10 s for the first one after a start ([performance.md](../performance.md)). D4 done for light that is kept: a load of the station takes 0.8 s (default) and 1.0 s (night), was 8.1 and 14.3, and 0.55 s with no extension. D5, loads, done: with no light kept the station loads in 1.3 s (default) and 2.2 s (night), was 8.1 and 14.3, with a coarse draft of its light, and the finished light comes in 15 and 25 s later while the player plays; nobody and nothing on the map is disturbed by it. D5, edits, done: an edit shows within 0.3 to 0.6 s (default) and 0.4 to 1.2 s (night), was up to 5.2 and 9.0 s (over the limit of 1 s: the lamp of the hall moved at night, 1.0 to 1.2 s), with the last finished light and what the edit changes straight away; its finished light comes 1 to 15 s later. Closed without being built: finishing first what the player sees. Little is seen (up to 18% of the light in view, 29% all around), but draft and finished light look the same there (at most 4% of a picture off by 0.05 of full brightness), and at night each more step costs a frame of about 100 ms ([performance.md](../performance.md)) |
| E | Moonlight throws no shadows of its own; the sun's are in the map's light. Task 17 | done (2027-01-01): all light of the night is made from nothing with the moon where its disc stands, 23.5 degrees; walls, ground, the 3D skybox, characters, props and moving shadows follow it. `disc.position` stays an optional key that moves the disc alone; the night does not use it |

### Light that follows an edit (owner, 2027-01-02)

While a lamp or a room is edited, stand-in lights shine in real time in place of its baked lamps; the bake runs behind and takes over by itself a
few seconds after the last edit. The player's flashlight and maps without a file stay as they are.

- A stand-in is a clean cone with the lamp's colour, strength, falloff and edge (`inner`, `outer`, `exponent`, counted from the middle ray). It
  lights all that the flashlight lights: walls, props, people, doors, loose things, the weapon in the hands.
- A lamp that shines all around hangs on a surface: one cone of 120 straight away from that. One far from any surface: two cones back to back whose
  weights add up to one where they overlap.
- All lamps that reach the edited place go dark together and get stand-ins; the light they bounce is missing until the bake is done.
- Things added, removed or moved count as edits of the light too, single or as a group (what one fixture built, or brushes picked by hand).

| ID | Task | Needs | Size | Status |
|---|---|---|---|---|
| L1 | A drone's light can be set: brightness, colour, cone, distance, a clean circle | none | M | next |
| L2 | A lamp of a map file can go dark at once without a bake, models too; then live cone lamps (the plaza) | L1 | L | open |
| L3 | Lamps that shine all around: the sauna first, then the rooms and the hall | L2 | L | open |
| L4 | Furniture, fixtures and brushes moved, added, removed and resized under stand-ins, in groups too | L3 | L | open |

### Reported in the game (2027-01-01, evening)

Five reports of the owner, style `night`, build of `fa648535` (release, macOS, Apple M1 Pro). None is reproduced yet. "Times
less light" is worked out from the report's picture and the average colour of the installed textures, so it is rough. Do F1
before F4: a red-brown door under cold light looks darker still.

| ID | Priority | Item | Status |
|---|---|---|---|
| F1 | P2 | The `noexit` doors of the hall are still too dark | done (2027-01-01): at night as bright as the wall beside them, by day as before |
| F2 | P2 | The ladder of `station_west` is too dark for the wall behind it, one brightness from top to bottom, and throws no shadow | done (2027-01-01) |
| F3 | P2 | Long shadows only where moon or sun reach, night and day | done (2027-01-02) |
| F4 | P3 | The two big lamps of the hall: cold, and stronger than the lanterns | done (2027-01-02) |
| F5 | P3 | A real lamp over the station's entrance, lit at night, switched off by day | done (2027-01-02) |
| F6 | P2 | Every model door as bright as the walls around it, day and night | done (2027-01-02): wherever a map file is loaded |

**F1. The `noexit` doors** (`prop_door_rotating` 739 and 740, hammerid 865683 and 865688, `models/props_c17/door01a_skin3`)

- **Seen:** `setpos -3603.813477 -1713.849487 64.031250; setang 0.555614 -342.587402 0`. The doors are nearly black beside
  a well lit wall; so is the underside of the recess above them.
- **Not the texture alone:** the door gets at least 2.5 times less light than the wall, even if the wall were white. Yet
  `debug_light` finds five lamps that reach the place just in front of it. The lamps' own light seems not to reach the model.
- **Done:** a model that moves keeps a light point in such a leaf (`LightingData::model_sample`). Seen at night and by day, with
  `station_entrance` and the red doors. By day the doors stay darker than the wall: that is what the map's compiler recorded there.
- **Cause:** both doors' light points lie in a solid leaf of one unit, inside brush 482
  (`tools/toolsnodraw`). `LightingData::open_sample` takes that leaf for unusable, tries `+x` first and moves the point behind the brush,
  which then stops all lamps of the hall. From the unmoved point they arrive. The compiler named a leaf whose samples this one
  borrows, so the point can stay. Static props go the same way as before: four barricades near `-928 -1604 124` would get sun by day
  in the stock look, so they wait for a look at retail ([retail-differences.md](retail-differences.md), "Static props lit from inside a wall"). The dark underside of the recess is another thing: the lamps hang above it.
- **Before:** called fixed twice, in MODLOG 2026-12-29 "Fix black stock doors" and as B3.
- **Done when:** the doors are as bright as their texture under the light of the wall beside them, by day and at night, and
  `station_entrance` and the other doors of the map look as before or better.

**F2. The ladder** (`station_west_ladder.metal_1_0`, `ladder.metal`, `models/props_c17/metalladder002`)

- **Seen:** `setpos -3309.061035 -894.446350 192.031250; setang -0.632174 -1621.940552 0`.
- **Two parts:** its texture is about six times darker than the plaster, and it gets about five times less light than the wall
  right behind it, lit by the same lamp (`corridor.station_west_lamp.ceiling.dome_20_light`, 180 units away). Only the second is a fault.
- **Asked too (owner, same evening):** light and shadow on the ladder as the flashlight makes them. Seen from above with the lamp of the
  attic on and that of the corridor off, `setpos -3356.714355 -889.174194 320.031250; setang 64.444000 -2698.730225 0`: the edge of
  the hatch leaves the wall black below it, yet the ladder stays as bright there as above, and no rung has a shadow on the
  wall. Wanted: `setpos -3345.539062 -869.033813 320.031250; setang 45.897968 -2689.359619 0` with the flashlight.
- **Light done:** each lamp has levels of its own (`ModelAmbient::levels`), put together from those that are on. Seen in both styles with either
  lamp, both and none.
- **Shadow done:** a model that asks for it (`_lightingshadow`) takes its share out of each lamp's light on the faces behind it, in texels of one
  unit (`ext/bake/relight/shade.rs`). It lies in each lamp's own layer, so it follows the lamp that is on. Seen in both styles with either lamp,
  both, none and the flashlight; an edit's draft and finished light show it alike. Limits: only lamps of map files throw it, and it
  does not fall on models or stains (overlays).
- **Cause of the one brightness:** the ladder is lit at twelve heights (`_lightingspan`, `Gather::model`), which
  worked on 2026-12-21. The brightest height and the twelve levels are taken from the light without switched lamps, and since the
  switches of 2026-12-28 both lamps here have one. What is left is noise; it picked the top, inside the hatch. Each lamp needs
  levels of its own, put together when one is switched: with one set for all, the ladder glows below the hatch while the
  corridor is dark. Not the same path as F1.
- **No shadow on the wall:** models of the kit stop no light in the bake (`casters`, `ext/bake/scene.rs`, knows doors' panels and
  brushes), and the ladder has `disableshadows`. A rung is thinner than a texel of the wall's light.
- **First:** look at it in `default` too, and with each of the two lamps off and on.
- **Done when:** the ladder gets the light of the wall behind it at each height, with either lamp, both or none; the hatch's
  shadow crosses ladder and wall at the same height; rails and rungs have a soft shadow on the wall that fits the lamp that
  is on. If it still looks too dark then, a `look` with a lighter tint is a choice for the owner.

**F3. Long shadows only where moon or sun reach**

- **Seen:** `setpos -3411.153076 -1019.346497 64.031250; setang 43.257687 -600.713318 0`: the bucket `station_west_bucket_15` has a
  shadow more than twice its height, away from the moon, in a closed room.
- **Cause:** a map has one direction for all its moving shadows (`shadow_control`), indoors too. The installed one is 80 degrees steep, so
  by day shadows stay under things. The night sets it to the moon's 23.5 degrees (`turn_shadows`, `ext/outdoors.rs`), and a shadow
  becomes 2.3 times as long as its caster is high.
- **Done:** `turn_shadows` leaves the map's `angles` alone and writes `sun_angles`, which the core takes for casters that the sun reaches
  (`host/shadows/sun.rs`; [non-retail-features.md](../non-retail-features.md), "Shadows along the sun"). By day the file asks with `"sun": { "shadows": true }`. Seen
  in both styles: the bucket, people and crates on both sides of the edge of the light, a citizen running into it, a crowd of 24 across it. At night a
  bucket carried into the light and back; by day a citizen in the hall's stripes and a bucket standing in the sun.
- **Asked:** a caster that the moon does not reach keeps the map's own steep direction. A ray towards the moon, not "sees sky", and against
  the walls that a map file adds too. Asked again when the caster has moved some units, not each frame, and the
  two shadows crossfade over 1 s, as a silhouette and its blob do now (owner, 2027-01-01).
- **By day too** (owner, 2027-01-01): in `default` a caster in the sun gets a shadow along the baked sunlight (`light_environment`, 35 degrees
  high, 1.4 times its height), one in the shade keeps the steep one. The map file asks for it; HL2 without a map file stays as the
  original, and does no such work.
- **Mind:** buildings shade about nine tenths of the plaza from a moon so low, so most things out there get the steep shadow too. The edge
  of moonlight, where the direction changes, is on the plaza (`y -1700`, `x` about `-1530`), not at the station's door. By day the sun reaches
  half of the plaza, and lays narrow stripes through the high windows of the hall; the crossfade keeps a shadow calm there.
- **Done when:** nothing in the shade throws a long shadow, at night or by day, people and crates in moonlight or sunlight do, and a walk across
  the edge of the light or through the hall's stripes shows no jump and no flicker.

**F4. The big lamps of the hall** (done 2027-01-02)

- Style `night`: glass and light of both lamps in the colour of the map's own lamp by the corridor (hammerid 855983), and stronger than
  before; the lanterns on the wall a little warmer and weaker. The hall is lit cold from above with warm spots at the lanterns.

**F5. A lamp over the entrance** (done 2027-01-02)

- A `light_cagelight02` hangs on the inner side of the arch, 112 units before the doors. It is there in both styles, and lit only at night
  (owner, 2027-01-02): the file has the model that is off, and `night` takes it out and puts the lit one there, with a light all around.
  The light without a lamp is gone.

**F6. Dark doors, for good** (done 2027-01-02)

- **Cause:** a model is lit at one point. That of a closed door lies in its frame or on the floor under it, where no light comes.
- **Now:** each side of a door takes what comes to the places right before it, by height, wherever it swings, and follows the lamps
  (`modkit_core::lighting::SideLight`). Only while a map file is loaded for the map: without one the map looks as retail does (owner,
  2027-01-02), after an unload too.
- **The check that stays:** `owned_station_doors_are_as_bright_as_the_walls_around_them`, for every model door of the station, by day and at night.
  Closed, each side is compared with the walls beside it at three heights, and fails at less than half or more than twice their light. Where no
  wall is beside it (one side of `door_serviceentrance`) only its top is, with the wall above. The doors of a map file have one light from top
  to bottom, and are compared with the mean of their walls. Two degrees open no side may have changed by more than a fifth. Open,
  the mean of both sides has to be at least a quarter of the darker room's walls and at most twice the brighter room's.
- **As it is meant to be:** a side of an open door that faces away from the lamp is in shade, and darker than the wall it stands at. Light baked for
  the frosted pair standing open has 0.04 to 0.05 on such a side and 0.2 to 0.58 on the other, the light by side 0.07 to 0.11 and 0.22 to 0.45
  (walls 0.44 to 0.72).

## Where map styles are going (owner's draft idea, 2026-12-22; nothing decided, no task yet)

The ultimate goal of styles is time travel: one map at any time of day, in any weather and season.

- **Three kinds of style, used together:**

  | Kind | Values | What it changes |
  | --- | --- | --- |
  | Season | autumn (the installed look, the default), winter, spring, summer | foliage and ground |
  | Weather | such as clear, cloudy | 2D sky and precipitation |
  | Time | morning, day, evening, night | place of the sun or moon, and the 2D sky |

- **Commands:** `map_ext reload summer cloudy night_moon`, `map_ext reload winter clear morning`.
- **What fits already:** a style says only what differs from the top level (15), so several can be laid over each other.
- **Proposed, not decided:** a `kind` on each style, so that `map_ext reload winter` changes the season alone; an entry for a combination such as `cloudy night_moon`, since weather and time both choose the sky; an order for whatever else two kinds both set.
- **Needs first:** 17 (the light); the sky, sun disc and fog are there (16). Also missing: models swapped by style, for bare or snowy trees, and rain and snow (`func_precipitation`), which the game does not have yet.
- **Cost:** a light bake for each pair of weather and time that is used, kept on disk (D5). A season adds one only where its materials hand on other light.

## Decisions (owner, 2026-12-22)

| ID | Decision |
|---|---|
| D1 | Core's table of reflection strengths becomes a table of material looks. Done without a table: the look is in the material's name (task 5). |
| D2 | A leaf with a painted handle gets no other one by default, unless its descriptor puts one over it (2026-12-28). Everywhere else the handle sits where the game's doors have it, 44 up, or in the middle of a lower edge. |
| D3 | Lamps that can go out (in a circuit, breakable or flickering) give no bounced light, as the map compiler does it. Their rooms are darker than now. |
| D4 | `prompt` may run every console command, other cheats included, without a setting. |
| D5 | The finished light of every style is kept on disk, several side by side. One is baked again when its style changes and deleted when that is removed or long unused. |
| D6 | The number of light layers is not held to Source's limits: a live map editor is beyond retail anyway. |

## Left out on purpose

- Surfaces curved both ways, such as domes. Panes and simple solids cannot be flat there.
- Bent door leaves and sashes. They turn as one flat piece, so their frame is flat too; only the hole follows the wall.
- Glass that bends between its bars. Each pane is flat, so it breaks as one.
- Windows and doors in floors and ceilings. Only stair and ladder holes are cut there.

## Where each part of the request went

| Request | Task |
|---|---|
| Move brush-made fixtures out of the map file, and keep it so | 1 |
| Cutout follows the inner side, `)))` | 3 |
| Mixed walls, `)\|\|`, such as a door into the round room | 2 (geometry), 3 (facades), 4 (between rooms) |
| Convex, concave and wavy; vertical and horizontal; floors and ceilings | 2 (geometry), 14 (rooms, floors, ceilings) |
| Same logic for windows, doors, ladders, stairs, frames | 2, 4 |
| Left window takes the right one's design, on a flat wall | 2 |
| Lamp health | 9 |
| Lamp effects | 12 |
| Switches and buttons | 8 (light that switches), 11; retail buttons in [retail-differences.md](retail-differences.md) |
| Tint, gloss, opacity and self-illumination on materials | 5; models 13 |
| Reusable window templates | 6 |
| Handles and knobs | 7 |
| Custom map styles, `reload` with a style, sky setup in the default style | 15 |
| Seasons, weather and times of day, combined | draft: "Where map styles are going" |
| Sun position, colour, brightness and sprite | 16 (what is seen), 17 (the light) |
| 2D skybox as a material | 16 |
| 3D skybox customised like the map | 18 |
| `prompt` command and its setup skill | 19 |
| Baked light that follows doors and lamps | 8 (lamps), 20 (doors) |
| NPCs walk through what a file builds | 21 |
| Trust the measured buildings instead of measuring again | 23 |
| Less text read for each edit | 24, 25 |
