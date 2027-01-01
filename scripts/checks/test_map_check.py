"""Tests of the map extension check (no game is started)."""

import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

REPO = Path(__file__).resolve().parents[2]
SKILL = REPO / ".agents" / "skills" / "hl2-map-ext"
sys.path.insert(0, str(SKILL / "scripts"))

import map_check  # noqa: E402

FACADE = {"facade_id": "main", "corner": [0, 0, 0], "facing": 0, "width": 128, "height": 128,
          "openings": [{"opening": "glass.window", "x": 100, "y": 20, "width": 20, "height": 40}]}
ROOM = {"room_id": "hall", "min": [-200, 0], "max": [-16, 100]}
DATA = {"buildings": [{"facades": [FACADE], "storeys": [{"z": [64, 184], "rooms": [ROOM]}]}]}


class MapCheckTests(unittest.TestCase):
    def test_comments_go_and_strings_stay(self):
        text = '{ // note\n "a": "x // y, ]", /* b */ "c": [1, 2,], }'
        self.assertEqual(json.loads(map_check.strip_jsonc(text)), {"a": "x // y, ]", "c": [1, 2]})

    def test_every_map_file_and_each_of_its_places_is_understood(self):
        for file in map_check.MAPS.glob("*_ext.json*"):
            data = json.loads(map_check.strip_jsonc(file.read_text(encoding="utf-8")))
            for building in map_check.parts(data):
                for facade in building.get("facades", []):
                    map_check.place_view(data, facade["facade_id"])
                    for number in range(len(facade["openings"])):
                        map_check.place_view(data, f"{facade['facade_id']}.{number}")
                for storey in building.get("storeys", []):
                    for room in storey["rooms"]:
                        map_check.place_view(data, room["room_id"])

    def test_places_are_looked_at_in_finished_light(self):
        said = ["light: a draft, the finished one is under way"] * 2 + ["light: finished"]
        game = map_check.Game(Path("nowhere"))
        game.send = lambda line: said.pop(0)
        with mock.patch.object(map_check.time, "sleep"):
            game.lit()
        self.assertEqual(said, [])

    def test_light_alone_is_a_second_picture_and_the_game_is_put_back(self):
        with tempfile.TemporaryDirectory() as folder:
            folder, said = Path(folder), []

            def picture():
                said.append("picture")
                image = folder / f"{len(said)}.png"
                image.write_text("image")
                image.with_suffix(".json").write_text(json.dumps({}))
                return image

            game = map_check.Game(folder)
            game.send, game.picture = lambda line: said.append(line) or line, picture
            with (mock.patch.object(map_check.time, "sleep"), mock.patch.object(map_check, "OUT", folder / "out"),
                  mock.patch.object(map_check, "REPO", folder), mock.patch.object(map_check, "summary", lambda shot: [])):
                game.look_at((0, 0, 64, 0, 0), "hall", True, True, True)
            self.assertEqual(said[2:], ["debug_geometry 0", "debug_light 0", "picture",
                                        "debug_light 2", "picture", "debug_light 0"])
            self.assertEqual(sorted(p.name for p in folder.rglob("*.*")), ["hall-light.png", "hall.png"])

    def test_an_opening_is_seen_from_the_street_on_every_side(self):
        # The middle of the opening is 110 along the wall, to the right as seen from the street.
        for facing, along, out in ((0, (0, 1), (1, 0)), (90, (-1, 0), (0, 1)),
                                   (180, (0, -1), (-1, 0)), (270, (1, 0), (0, -1))):
            x, y, z, yaw, pitch = map_check.facade_view(dict(FACADE, facing=facing), "0")
            away = x * out[0] + y * out[1]
            self.assertGreater(away, 0)
            self.assertEqual((z, round(pitch)), (40, 0))
            radians = map_check.math.radians(yaw)
            step = away / -(map_check.math.cos(radians) * out[0] + map_check.math.sin(radians) * out[1])
            hit = (x + step * map_check.math.cos(radians), y + step * map_check.math.sin(radians))
            self.assertAlmostEqual(hit[0] * along[0] + hit[1] * along[1], 110, places=3)

    def test_places(self):
        self.assertEqual(map_check.place_view(DATA, "1,2,3,90,-5"), (1, 2, 3, 90, -5))
        x, y, z, _, _ = map_check.place_view(DATA, "hall")
        self.assertTrue(-200 < x < -16 and 0 < y < 100 and 64 < z < 184)
        for wrong, named in (("attic", "main, hall"), ("main.4", "0 to 0")):
            with self.assertRaisesRegex(map_check.CheckError, named):
                map_check.place_view(DATA, wrong)

    def test_a_wing_has_places_and_a_pose_of_its_own(self):
        wing = {**DATA["buildings"][0], "wing_id": "bay", "pose": [1000, 0, 0]}
        data = {"buildings": [{"pose": [0, 500, 90], "wings": [wing]}]}
        x, y, *_ = map_check.place_view(data, "hall")
        there, aside, *_ = map_check.place_view(DATA, "hall")
        self.assertEqual((x, y), (there + 1000, aside))

    def test_a_style_has_places_of_its_own(self):
        data = {**DATA, "styles": [{"style": "Night", "buildings": DATA["buildings"]}]}
        data["buildings"] = []
        self.assertEqual(map_check.place_view(data, "hall", "night"), map_check.place_view(DATA, "hall"))
        with self.assertRaises(map_check.CheckError):
            map_check.place_view(data, "hall")

    def test_a_place_may_start_with_a_minus(self):
        self.assertEqual(map_check.spaced(["--see", "-3328,-870,128,180,0", "hall", "--shot"]),
                         ["--see", " -3328,-870,128,180,0", "hall", "--shot"])

    def test_report_keeps_what_matters(self):
        noise = 'rcon from "127.0.0.1:1": command "x"\nmap_ext: reading m\nmap_ext: 3 edits on hl2/m\n'
        good = noise + "map_ext: live: 2 surfaces changed"
        self.assertEqual(map_check.report(good), (["map_ext: live: 2 surfaces changed"], False))
        refused = "map_ext: m: main: unknown room x; keeping the previous set"
        self.assertEqual(map_check.report(f"{noise}{refused}\nmap_ext: live: nothing differs"), ([refused], True))
        missing = "a/b: VMT absent: materials/a/b.vmt"
        self.assertEqual(map_check.report(f"{good}\n{missing}")[1], True)

    def test_a_map_loaded_again_is_settled_after_its_own_report(self):
        read = ("map_ext: 3 edits on hl2/m\nmap_ext: loading the map again: its entities change\n"
                "map extension hl2-map-extensions: 3 edits on hl2/m\nLoaded hl2/m\n")
        self.assertTrue(map_check.DONE.search(read))
        self.assertFalse(map_check.SETTLED.search(read), "the player is not back in place yet")
        self.assertTrue(map_check.SETTLED.search(read + "map_ext: 3 edits on hl2/m\n"))

    def test_a_file_the_game_cannot_read_fails_at_once(self):
        game = map_check.Game(Path("no such folder"))
        game.console = lambda: ""
        refused = "map_ext load: a.jsonc: unknown field `wall`"
        game.send = lambda line: refused
        self.assertEqual(game.load(Path("a.jsonc")), ([refused], True))
        sent = []
        game.send = lambda line: sent.append(line) or refused
        game.load(Path("a.jsonc"), "night")
        self.assertEqual(sent, ["map_ext load a.jsonc night"])
        game.send = lambda line: "Unknown or unimplemented command: map_ext"
        with self.assertRaises(map_check.CheckError):
            game.load(Path("a.jsonc"))

    def test_summary_names_the_parts_in_view(self):
        sides = [{"side": "+x", "material": "wood/a"}]
        shot = {"crosshair": {"brush": 7, "side": "+x", "point": [1.5, 2, 3]},
                "brushes": [{"index": 7, "made_by": "house/hall/floor", "sides": sides},
                            {"index": 8, "made_by": "house/hall/floor"}, {"index": 9}]}
        self.assertEqual(map_check.summary(shot), ["  middle: house/hall/floor, wood/a, at 1.5 2 3",
                                                   "  in view: house/ hall/floor x2"])

    def test_the_guide_names_only_what_exists(self):
        guide = (SKILL / "SKILL.md").read_text(encoding="utf-8")
        entities = REPO / "plugins/hl2-map-extensions/entities"
        # A file may contain one descriptor or a catalog. Recipes can also
        # define a window locally before referring to it by name.
        names = set()
        for path in entities.glob("*.json*"):
            data = json.loads(map_check.strip_jsonc(path.read_text(encoding="utf-8")))
            names.update(entry["id"] for entry in data.get("descriptors", [data]))
        names.update(map_check.re.findall(r'"id": "([^"]+)", "kind": "window"', guide))
        for name in map_check.re.findall(r'"opening": "([^"]+)"', guide):
            self.assertIn(name, names)


if __name__ == "__main__":
    unittest.main()
