import tempfile
import unittest
from pathlib import Path

from architecture import CONCRETE_PLUGIN, test_mask, text_bytes


class ConcretePlugin(unittest.TestCase):
    def test_core_may_not_name_a_plugin(self):
        for text in ["hl2-debug = { workspace = true }", "use hl2_advanced_options::ui;",
                     '#[cfg(feature = "debug-tools")]', '#[cfg(feature = "advanced-options")]']:
            self.assertTrue(CONCRETE_PLUGIN.search(text), text)

    def test_unrelated_names_pass(self):
        for text in ["hl2_debug_overlay_helper", "pub mod extensions;", 'feature = "pure"']:
            self.assertFalse(CONCRETE_PLUGIN.search(text), text)


if __name__ == "__main__":
    unittest.main()


class TextBytes(unittest.TestCase):
    def test_line_ends_do_not_change_the_size(self):
        with tempfile.TemporaryDirectory() as folder:
            lf, crlf = Path(folder, "lf.md"), Path(folder, "crlf.md")
            lf.write_bytes(b"- one rule\n- another\n")
            crlf.write_bytes(b"- one rule\r\n- another\r\n")
            self.assertEqual(text_bytes(lf), 21)
            self.assertEqual(text_bytes(crlf), 21)


class TestMask(unittest.TestCase):
    def masked(self, *code):
        mask = test_mask(Path("code.rs"), list(code))
        return [line for line, test in zip(code, mask) if test]

    def test_a_field_ends_at_its_comma(self):
        field = ["#[cfg(test)]", "anew: Default::default(),"]
        self.assertEqual(self.masked("Gather {", *field, "}", "fn next() {", "}"), field)

    def test_an_item_goes_on_past_its_arguments(self):
        item = ["#[cfg(test)]", "fn dark(", "texels: usize,", ") -> Self {", "}"]
        self.assertEqual(self.masked(*item, "fn next() {", "}"), item)
        self.assertEqual(self.masked("#[cfg(test)]", "mod tests;", "mod next;"),
                         ["#[cfg(test)]", "mod tests;"])
