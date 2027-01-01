"""Offline tests for the FreeShow caption compiler. No language checkout needed."""

from pathlib import Path
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import import_languages as languages


class CaptionCompiler(unittest.TestCase):
    def translate(self, entries, label):
        return languages.translation(entries, label, {"slide": "tools.slide"})

    def test_compound_is_all_or_nothing(self):
        entries = {"actions": {"import": "Importer"}, "formats": {"clipboard": "Presse-papiers"}}
        label = "Import from clipboard"
        self.assertEqual(self.translate(entries, label), "Importer · Presse-papiers")
        for value in [None, "", [], " ", "x" * 121, "X\nY", "$1", "{name}", "<b>text</b>",
                      "%s", "A\u202eB", "\u0000", "\u0085"]:
            entries["formats"]["clipboard"] = value
            self.assertIsNone(self.translate(entries, label))
        self.assertIsNone(self.translate({}, label))

    def test_marker_spacing_and_language_specific_punctuation(self):
        entries = {"tools": {"slide": "Page"}}
        for prefix in ("+ ", "+  ", "‹ ", "‹  ", ""):
            self.assertEqual(self.translate(entries, prefix + "Slide"), prefix + "Page")
        self.assertEqual(self.translate(entries, "Slide  ›"), "Page  ›")
        self.assertEqual(self.translate(entries, "Slide…"), "Page…")
        entries["tools"]["slide"] = "Page..."
        self.assertEqual(self.translate(entries, "Slide…"), "Page...")

    def test_no_file_or_title_interpolation(self):
        entries = {"actions": {"export": "Exporter"}}
        self.assertEqual(self.translate(entries, "Export PowerPoint…"), "Exporter PowerPoint…")
        for title in ["My slide", "Export user.doc", "Export /tmp/test", "Export show #10"]:
            self.assertIsNone(self.translate(entries, title))

    def test_exact_source_caption_overrides_compound(self):
        entries = {"clear": {"audio": "Effacer le son"}}
        self.assertEqual(languages.translation(entries, "Clear audio", {"clear audio": "clear.audio"}),
                         "Effacer le son")


if __name__ == "__main__":
    unittest.main()
