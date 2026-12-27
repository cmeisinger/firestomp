"""Tests of get-line6-data.py, with made-up files.

    python -m unittest discover tests
"""

import contextlib
import importlib.util
import io
import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPT = Path(__file__).resolve().parent.parent / "tools" / "get-line6-data.py"
spec = importlib.util.spec_from_file_location("get_line6_data", SCRIPT)
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)

MODELS = {
    "HD2_DistMinotaur": "Minotaur",
    "HD2_DistMinotaurStereo": "Minotaur",
    "HD2_AmpWhoWatt": "WhoWatt 100",
    "HD2_PreampWhoWatt": "WhoWatt 100",
    "HD2_Unnamed": "",
}
CATALOG = {
    "categories": [
        {"id": 0, "name": "Input", "models": ["HD2_Input"]},
        {
            "id": 1,
            "name": "Distortion",
            "subcategories": [{"models": ["HD2_DistMinotaur", {"id": "HD2_DistMinotaurStereo"}]}],
            "models": ["HD2_DistMinotaur", "HD2_Unnamed"],
        },
        {"id": 11, "name": "Amp", "models": ["HD2_AmpWhoWatt"]},
        {"id": 12, "name": "Preamp", "models": ["HD2_PreampWhoWatt"]},
    ]
}


class Script(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.source = self.root / "res"
        (self.source / "icons_models").mkdir(parents=True)
        (self.source / "icons_models" / "a.png").write_bytes(b"png")
        for name in tool.FILES:
            (self.source / name).write_text("{}")
        (self.source / tool.FILES[0]).write_text(json.dumps(CATALOG))
        models = [{"symbolicID": id, "name": name} for id, name in MODELS.items()]
        # HX Edit writes some of its files with a mark at the start.
        (self.source / "HD2.models").write_text(json.dumps(models), encoding="utf-8-sig")
        self.names = self.root / "real-names.json"
        for name, value in {"OUT": self.root / "line6-data", "NAMES": self.names}.items():
            patch = mock.patch.object(tool, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    def run_it(self, *arguments):
        said = io.StringIO()
        with (
            mock.patch.object(sys, "argv", ["x", *(arguments or [str(self.source)])]),
            contextlib.redirect_stdout(said),
        ):
            tool.main()
        return said.getvalue()

    def entries(self):
        return json.loads(self.names.read_text(encoding="utf-8"))

    def test_everything_is_gathered(self):
        said = self.run_it()
        self.assertEqual((self.root / "line6-data" / "icons_models" / "a.png").read_bytes(), b"png")
        self.assertIn("Copied 4 files and 1 pictures", said)
        self.assertIn("Do not pass on or commit line6-data/", said)
        self.assertIn("4 models, 4 without a real name", said)
        self.assertIn("HD2_DistMinotaur: Minotaur\n", said)
        # Sorted, one to a line, so that a change is easy to see. Line 6's own names stay out of it.
        ids = ["HD2_AmpWhoWatt", "HD2_DistMinotaur", "HD2_DistMinotaurStereo", "HD2_PreampWhoWatt"]
        self.assertEqual(self.entries(), [{"real": "", "ids": [model_id]} for model_id in ids])
        self.assertEqual(len(self.names.read_text(encoding="utf-8").splitlines()), 6)

    def test_names_set_by_hand_stay(self):
        by_hand = [
            {"real": "Shure SM57", "ids": ["57 Dynamic"]},
            {"real": "My Klon", "ids": ["HD2_DistMinotaur", "HD2_DistMinotaurStereo"]},
            {"real": "", "ids": ["HD2_PreampWhoWatt"]},
        ]
        self.names.write_text(json.dumps(by_hand), encoding="utf-8")
        said = self.run_it()
        self.assertEqual(
            self.entries(),
            [by_hand[0], {"real": "", "ids": ["HD2_AmpWhoWatt"]}, *by_hand[1:]],
        )
        self.assertIn("2 without a real name", said)
        self.assertNotIn("Minotaur", said)
        before = self.names.read_bytes()
        self.assertEqual(self.run_it(), said, "what has no name is said every time")
        self.assertEqual(self.names.read_bytes(), before)

    def test_no_hx_edit_is_explained(self):
        with self.assertRaisesRegex(SystemExit, "Install HX Edit"):
            self.run_it(str(self.root / "nowhere"))
        self.assertFalse(self.names.exists())

    def test_nothing_comes_from_the_internet(self):
        text = SCRIPT.read_text(encoding="utf-8")
        self.assertNotRegex(text, r"urllib|http|socket|requests")


class Kept(unittest.TestCase):
    """The real names in this repository."""

    def test_a_line_has_a_name_and_its_models(self):
        entries = json.loads(tool.NAMES.read_text(encoding="utf-8"))
        self.assertEqual({tuple(entry) for entry in entries}, {("real", "ids")})
        firsts = [entry["ids"][0] for entry in entries]
        self.assertEqual(firsts, sorted(firsts))

    def test_nothing_of_line_6_gets_into_git(self):
        root = tool.NAMES.parent
        self.assertIn("/line6-data/", (root / ".gitignore").read_text(encoding="utf-8").split())
        command = ["git", "ls-files", "--cached", "--others", "--exclude-standard"]
        done = subprocess.run(command, cwd=root, capture_output=True, encoding="utf-8", check=False)
        if done.returncode:
            self.skipTest("this is no copy from git")
        theirs = re.compile(r"(^|/)(line6-data[^/]*/|icons_models/([A-Z]|icon-|placeholder))|\.(hxf|hxb|exe|dmg)$")
        self.assertEqual([path for path in done.stdout.splitlines() if theirs.search(path)], [])


if __name__ == "__main__":
    unittest.main()
