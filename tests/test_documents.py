"""What the documents link to and show is there."""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).parent.parent
DOCUMENTS = [ROOT / "README.md", *sorted((ROOT / "docs").glob("*.md"))]


def anchors(document):
    """What GitHub calls the headings of a document in a link."""
    headings = re.findall(r"^#+ (.+)$", document.read_text(encoding="utf-8"), re.MULTILINE)
    return {re.sub(r"[^\w\- ]", "", heading.lower()).strip().replace(" ", "-") for heading in headings}


class Documents(unittest.TestCase):
    """The README and what is in `docs/`."""

    def test_links_and_pictures_lead_somewhere(self):
        """Every file, picture and heading that is named exists."""
        for document in DOCUMENTS:
            text = document.read_text(encoding="utf-8")
            for link in re.findall(r'\]\(([^)\s]+)\)|src="([^"]+)"', text):
                path, _, heading = "".join(link).partition("#")
                if ":" in path or path.startswith("../../"):  # on the internet, or a page of GitHub
                    continue
                target = document.parent / path if path else document
                with self.subTest(document=document.name, link="".join(link)):
                    self.assertTrue(target.exists())
                    if heading:
                        self.assertIn(heading, anchors(target))

    def test_every_picture_of_the_manual_is_shown(self):
        """No picture is left over from an earlier manual."""
        text = (ROOT / "docs" / "manual.md").read_text(encoding="utf-8")
        for picture in (ROOT / "docs" / "manual").iterdir():
            self.assertIn(f"manual/{picture.name}", text)


if __name__ == "__main__":
    unittest.main()
