"""Checks the parts of docs/style-code.md and docs/style-app.md that a program can check.

    python -m unittest discover tests
"""

import re
import shutil
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FOLDERS = ["src", "tests", "examples", "tools", "web", ".github", "docs"]
CODE = {".rs", ".js", ".mjs", ".css", ".html", ".py", ".yml"}
LONGEST_LINE = 120
# How each kind of file starts to say what it is for.
OPENINGS = {".rs": "//!", ".mjs": "//", ".py": '"""', ".css": "/*", ".js": "/*"}


def files():
    """Every file people here wrote: (its path from the top, its text)."""
    found = [*ROOT.glob("*.rs"), *(p for folder in FOLDERS for p in (ROOT / folder).rglob("*"))]
    for path in sorted(found):
        if path.suffix in CODE | {".md"} and "__pycache__" not in path.parts:
            yield path.relative_to(ROOT), path.read_text(encoding="utf-8")


class Style(unittest.TestCase):
    """Each test lists everything that is wrong, not just the first."""

    def none(self, wrong):
        """Fail if there is anything in the list, and show it."""
        self.assertFalse(wrong, "\n" + "\n".join(wrong))

    def test_spacing_is_even(self):
        wrong = []
        for path, text in files():
            if not text.endswith("\n") or text.endswith("\n\n"):
                wrong.append(f"{path} should end with one line break")
            for number, line in enumerate(text.splitlines(), 1):
                if "\t" in line or line != line.rstrip():
                    wrong.append(f"{path}:{number} has a tab, or spaces at its end")
        self.none(wrong)

    @unittest.skipUnless(shutil.which("node"), "needs Node")
    def test_the_drawings_are_what_their_list_says(self):
        checked = subprocess.run([shutil.which("node"), ROOT / "tools" / "draw-gear.mjs", "--check"],
                                 capture_output=True, text=True, check=False)
        self.assertEqual(checked.returncode, 0, checked.stderr)

    def test_nothing_secret_gets_into_git(self):
        ignored = (ROOT / ".gitignore").read_text(encoding="utf-8").split()
        kept = ["passcode.txt", "favorites.json", "usage.dat", "remote-storage.json", "s3-keys.json", "s3-keys.new",
                "passcode.new", "*.damaged*",
                "backups"]
        wrong = [f".gitignore should have /{name}" for name in kept if f"/{name}" not in ignored]
        # What Amazon's access key IDs look like.
        key = re.compile(r"\b(AKIA|ASIA)[A-Z0-9]{16}\b")
        wrong += [f"{path} has an AWS key in it" for path, text in files() if key.search(text)]
        self.none(wrong)

    def test_lines_are_not_too_long(self):
        self.none(
            [
                f"{path}:{number} has {len(line)} characters"
                for path, text in files()
                if path.suffix in CODE
                for number, line in enumerate(text.splitlines(), 1)
                if len(line) > LONGEST_LINE
            ]
        )

    def test_lines_of_documents_are_not_too_long(self):
        found = []
        for path in subprocess.run(["git", "ls-files", "*.md"], cwd=ROOT, capture_output=True, text=True,
                                   check=True).stdout.splitlines():
            for number, line in enumerate((ROOT / path).read_text(encoding="utf-8").splitlines(), 1):
                # A row of a table has to be one line.
                if len(line) > LONGEST_LINE and not line.lstrip().startswith("|"):
                    found.append(f"{path}:{number} has {len(line)} characters")
        self.none(found)

    def test_every_file_says_what_it_is_for(self):
        self.none(
            [
                f"{path} should start with {OPENINGS[path.suffix]}"
                for path, text in files()
                if path.suffix in OPENINGS and not text.startswith(OPENINGS[path.suffix])
            ]
        )

    def test_no_name_of_the_app_is_used_twice(self):
        """Its files become one script. There, a second function of a name silently takes the place of the first."""
        found = {}
        for path in sorted((ROOT / "web" / "app").glob("*.js")):
            text = path.read_text(encoding="utf-8")
            for name in re.findall(r"^(?:(?:async )?function|const|let) (\w+)", text, re.M):
                found.setdefault(name, []).append(path.name)
        self.none([f"{name} is in {' and '.join(places)}" for name, places in found.items() if len(places) > 1])

    def test_every_function_of_the_app_is_described(self):
        self.none(
            [
                f"{path}:{number + 1} {line}"
                for path, text in files()
                if path.suffix == ".js"
                for lines in [text.splitlines()]
                for number, line in enumerate(lines)
                if re.match(r"(async )?function ", line) and not lines[number - 1].endswith("*/")
            ]
        )

    def test_names_from_elsewhere_are_never_read_as_code(self):
        text = "".join(text for path, text in files() if path.suffix == ".js")
        unsafe = r"innerHTML|outerHTML|insertAdjacentHTML|document\.write|\beval\(|new Function"
        self.none(re.findall(unsafe, text))

    def test_colors_come_from_the_palettes(self):
        text = (ROOT / "web" / "app.css").read_text(encoding="utf-8")
        self.none(
            [
                f"app.css:{number} {line.strip()}"
                for number, line in enumerate(text.splitlines(), 1)
                if re.search(r"#[0-9a-f]{3,8}\b", line) and not line.strip().startswith("--")
            ]
        )

    def test_a_selector_has_one_rule(self):
        """Two rules for one thing in different places undo each other unnoticed."""
        text = (ROOT / "web" / "app.css").read_text(encoding="utf-8")
        text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
        text = re.sub(r"@keyframes[^{]*\{(?:[^{}]*\{[^{}]*\})*\s*\}", "", text)
        text = re.sub(r"@media[^{]*\{(?:[^{}]*\{[^{}]*\})*\s*\}", "", text)
        heads = [" ".join(head.split()) for head in re.findall(r"([^{}]+)\{", text)]
        self.none(sorted({head for head in heads if heads.count(head) > 1}))


if __name__ == "__main__":
    unittest.main()
