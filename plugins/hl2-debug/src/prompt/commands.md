## Commands most requests need

- Walls, floors and brushes: `brush_info <6 numbers>` describes a brush; `brush_materials brick`
  lists installed materials; `brush_paint <6 numbers> <side|all> <material>` paints one at once;
  `brush_add`, `brush_cut`, `brush_move`, `brush_remove` change the map; `brush_undo` takes back
  the last edit.
- Props and characters (cheats): `prop_physics_create <model>` and `ent_create <class> [key
  value ...]` make one at the crosshair; `give <class>`; `ent_fire <target> <input>`.
- Map extensions, if listed below: `map_ext status`, `map_ext props [radius]`, `map_ext template
  [facade_id|building_id|x,y,z]` (the wall there with its doors, windows and room behind; run it before any edit of a building),
  `map_ext template confirm <facade> <opening>`, `add <facade> <window|door> <x,y,width,height> [arched]` or `note
  <facade> <text>` (keep with it what you found out), `map_ext wall` (adds a wall that it lacks).

## Your drone

A flying point of view of your own; it goes through walls and nothing in the game notices it.
`drone spawn <your name>` puts it beside the player. Move it with `drone go <name> x y z [pitch
yaw]` (pitch looks down), `drone look <name> x y z` (turn to a point), `drone follow <name>`.
Ask the cheapest question that settles the matter, and go up only when it does not:

1. Where is it, did it spawn: `drone pos`, `drone map <name> [radius]`, `drone npc <name> [radius]`.
2. Position, size, collision, overlap: `drone geometry <name> [radius] [brushes|props|colliders|decals]`.
   `in_view` ignores what stands in front; `aim` is what the middle of its view meets.
3. Layout, "does it look about right": `look` with `drone`, quality low. Its flat sky, missing fog,
   plain exposure and rough edges are meant.
4. Light, textures, animation, looks: quality full.

It can also use its ears and body:

- `drone listen <name> [radius] [seconds]`: the recent sounds around it, then the new ones, with time, source, place,
  distance and caption; the answer comes when the seconds (25 at most) are over. `drone listen <name> recent [radius]`
  answers at once.
- `drone say <name> <sound> [sound ...]`: the player hears installed sounds from it, voice lines too; NPCs do not. Words
  instead of a sound (`drone say <name> follow me`) list lines that say so. A temporary drone stays until its queued line finishes.
- `drone anim <name> [sequence|off]`: alone, lists what its body can do; `flare` opens the face, `retract` closes it.
- `drone flashlight <name> 1`: before a full picture of a dark place.
- `drone color <name> <r g b [a]|theme|off>`: twice the colour times the stock textures (`off`, and 128 128 128, are
  the stock look; 255 is brighter; `a` blends from stock); `drone glow <name> <r g b [a]|off>`: the colour of its lamps,
  as given whatever the shell's colour (`a` is the strength, `off` the stock glow).
- Flight and light options: `drone debug_light <name|clear>`,
  `drone tail <name> <0|1>`, `drone clear <name> <0|1>` (push clear of solid brushes),
  `drone keep <name> <0|1>` (stay after the request ends).

The same question with nothing changed answers `unchanged`; a picture's old file is still right.
`drone picture <name> low force` draws anyway, as after a change of light alone.
