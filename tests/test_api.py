"""`docs/api.md` has every command, with its fields, and every address of the server.

It looks for them in the Rust code, so that nobody can add one without describing it.
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Where commands are, as the name of their enum. Each says so itself if it is moved.
COMMANDS = [("engine.rs", "Command"), ("web.rs", "Ours"), ("setlists.rs", "Wish"), ("tracks/mod.rs", "Order"),
            ("ideas/mod.rs", "Order")]
# Commands that have their fields in a struct.
ELSEWHERE = {"import": ("exchange.rs", "Import")}
# What only the web page needs: its own files, and the page that asks for Line 6's files.
OF_THE_PAGE = re.compile(r"/$|/line6|/setup\.js$|/app\.(css|js)$|/manifest\.webmanifest$|/.*\.(svg|png)$")


def source(name):
    """A file of the server without its comments and its tests."""
    text = (ROOT / "src" / name).read_text(encoding="utf-8")
    return re.sub(r"^\s*//.*\n", "", text.split("\n#[cfg(test)]\nmod tests")[0], flags=re.MULTILINE)


def body(name, kind, called):
    """What is between the braces of an enum or struct."""
    found = re.search(rf"^(?:pub )?{kind} {called} \{{\n(.*?)^\}}", source(name), re.MULTILINE | re.DOTALL)
    if not found:
        raise AssertionError(f"There is no {kind} {called} in src/{name}")
    return found[1]


def fields(text):
    """The names of the fields in a struct or a variant."""
    return set(re.findall(r"(?:^|[{,])\s*(?:pub )?([a-z_][a-z0-9_]*):", text, re.MULTILINE))


def commands():
    """Every command as phones call it, with its fields."""
    known = {}
    for name, called in COMMANDS:
        text = body(name, "enum", called)
        if re.search(r"\brename\s*=", text):
            raise AssertionError(f"{called} in src/{name} calls something by another name, which this does not read")
        text = re.sub(r"#\[[^\]]*\]", "", text)
        for variant, inside in re.findall(r"^    ([A-Z]\w+)(?:\([^)]*\)| \{(.*?)\})?,", text, re.MULTILINE | re.DOTALL):
            known[re.sub(r"(?<!^)(?=[A-Z])", "_", variant).lower()] = fields(inside)
    for command, (name, called) in ELSEWHERE.items():
        known[command] = fields(body(name, "struct", called))
    return known


def addresses():
    """Every address that an app can ask for, as `GET /uptime`."""
    for path in sorted((ROOT / "src").rglob("*.rs")):
        text = source(path.relative_to(ROOT / "src"))
        for route in re.finditer(r'\.route\(\s*"([^"]+)",', text):
            if OF_THE_PAGE.match(route[1]):
                continue
            # What answers is either right there or made by a function that only ever takes `GET`.
            what = text[route.end():].split(".route(")[0].split(".merge(")[0]
            if re.match(r"\s*post\(", what):
                yield f"POST {route[1]}"
                continue
            yield f"GET {route[1]}"
            if re.search(r"\)\.post\(", what.split(";")[0]):
                yield f"POST {route[1]}"


class Api(unittest.TestCase):
    """What an app can ask for, and what the document says of it."""

    def setUp(self):
        text = (ROOT / "docs" / "api.md").read_text(encoding="utf-8")
        rows = re.findall(r"^\| `([a-z_]+)` \|([^|]*)\| [^|]+ \|$", text, re.MULTILINE)
        self.commands = {command: set(re.findall(r"`([a-z_][a-z0-9_]*)`", named)) for command, named in rows}
        self.addresses = {address for row in re.findall(r"^\| (`(?:GET|POST) [^|]*) \|", text, re.MULTILINE)
                          for address in re.findall(r"`([^`]+)`", row)}

    def test_every_command_is_described_with_its_fields(self):
        known = commands()
        self.assertGreater(len(known), 60, "some were not found in the code")
        for command in sorted(self.commands.keys() | known.keys()):
            with self.subTest(command=command):
                self.assertEqual(self.commands.get(command), known.get(command))

    def test_every_address_is_described(self):
        known = set(addresses())
        self.assertGreater(len(known), 40, "some were not found in the code")
        self.assertEqual(self.addresses, known)


if __name__ == "__main__":
    unittest.main()
