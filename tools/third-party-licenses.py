"""Write THIRD-PARTY-LICENSES: the libraries that are in the program for the Raspberry Pi, and their licenses.

    python tools/third-party-licenses.py           writes the file
    python tools/third-party-licenses.py --check   only says whether it is up to date

Run it after every change to Cargo.lock. It asks cargo which libraries the program has, and copies the
license files that came with them. It uses nothing but what cargo has on this computer already, so run
`cargo fetch --locked` before it.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-LICENSES"
# The 64-bit system of the Raspberry Pi, and the 32-bit one.
TARGETS = ("aarch64-unknown-linux-musl", "arm-unknown-linux-musleabihf")
LINE = "=" * 80
FILES = re.compile(r"(licen[cs]e|copying|copyright|notice|unlicense)", re.IGNORECASE)

INTRO = """\
THIRD-PARTY LICENSES

The program for the Raspberry Pi has these libraries in it. Each keeps its own license, and none of them is
covered by this project's. A program for another computer can have a few others.

tools/third-party-licenses.py makes this file from Cargo.lock and the license files of the libraries. Where a
library offers a choice of licenses that has MIT in it, MIT is the one used here.
"""

MPL = """\
LIBRARIES UNDER THE MOZILLA PUBLIC LICENSE 2.0

These are used unchanged. Their source code is what the address leads to, and anybody may have it under the
Mozilla Public License 2.0, whose text is below. That license covers their files only, not the rest of the program.
"""

# These are in every program made with Rust for these targets, and cargo does not list them.
BUILT_IN = """\
WHAT COMES WITH RUST ITSELF

The program also has parts of the Rust standard library (https://github.com/rust-lang/rust, MIT OR Apache-2.0,
Copyright (c) The Rust Project Contributors), used here under MIT, and of musl (https://musl.libc.org, MIT,
Copyright (c) 2005-2020 Rich Felker, et al.). Both are under these terms. After them come musl and the parts of the
standard library that others made, each with its own words, and last a part of serde_json that its own license file does
not name. Rust's library also has adler2, cfg-if, libc, memchr and
miniz_oxide. Their licenses are further below, as the program uses them too.

"""
# Their own words, in tools/licenses, for the versions that Rust 1.100 has: look again when RUST in
# .github/workflows/tests.yml changes. Rust's library/Cargo.lock has the versions. Only the 32-bit program has the part
# from Android. The one of serde_json is there as its license files do not name whom that part came from: look again
# when serde_json changes.
NOTICES = (
    ("musl 1.2.5", "musl.txt"),
    ("memcpy for 32-bit ARM, in musl", "musl-arm-memcpy.txt"),
    ("The tables for Unicode in the Rust standard library, Copyright (c) 1991-2024 Unicode, Inc.", "unicode.txt"),
    ("Libraries inside the Rust standard library", "rust-parts.txt"),
    ("compiler-builtins 0.1.160, in the Rust standard library", "compiler-builtins.txt"),
    ("libm, in compiler-builtins", "libm.txt"),
    ("libunwind of LLVM, which comes with Rust", "libunwind.txt"),
    ("The code for reading decimals in serde_json 1.0.157", "serde-json-lexical.txt"),
)

MIT_TERMS = """\
Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
"""


def cargo(*arguments):
    """What cargo answers, without asking the network."""
    command = ["cargo", *arguments, "--offline", "--locked"]
    done = subprocess.run(command, cwd=ROOT, capture_output=True, encoding="utf-8", check=False)
    if done.returncode:
        sys.exit(f"cargo did not answer. Run `cargo fetch --locked` first.\n{done.stderr}")
    return done.stdout


def libraries():
    """Every library that ends up in the program, by name and version, as cargo describes it."""
    wanted = set()
    for target in TARGETS:
        tree = cargo("tree", "-e", "normal,no-proc-macro", "--target", target, "--prefix", "none", "-f", "{p}")
        wanted |= {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    known = json.loads(cargo("metadata", "--format-version", "1"))["packages"]
    found = [one for one in known if (one["name"], f"v{one['version']}") in wanted and one["source"]]
    return sorted(found, key=lambda one: (one["name"], one["version"]))


def license_files(library):
    """Its own license files, or those of the project it is a part of."""
    folder = Path(library["manifest_path"]).parent
    # The ones from git lie in a folder of their project, which has the license.
    places = [folder, *(folder.parents[:2] if library["source"].startswith("git") else [])]
    for place in places:
        found = sorted(p for p in place.iterdir() if p.is_file() and FILES.match(p.name))
        if found:
            return found
    return []


def texts(library):
    """The texts that count for this library."""
    said = library["license"] or ""
    found = license_files(library)
    offers_mit = "MIT" in re.split(r" OR |/", said)
    if offers_mit:
        mit = [p for p in found if "mit" in p.name.lower()]
        found = mit or found
    return ["\n".join(line.rstrip() for line in p.read_text(encoding="utf-8").strip().splitlines()) for p in found]


def notices():
    """The notices of what comes with Rust, and of what a library does not name itself, each under what it is for."""
    folder = ROOT / "tools" / "licenses"
    return [f"{what}\n\n{(folder / name).read_text(encoding='utf-8').strip()}\n" for what, name in NOTICES]


def described(library):
    """One line about it."""
    source = library["repository"] or library["homepage"] or f"https://crates.io/crates/{library['name']}"
    return f"  {library['name']} {library['version']} - {library['license']} - {source}"


def whole():
    """The text of the file."""
    found = libraries()
    is_mpl = [one for one in found if "MPL" in (one["license"] or "")]
    parts = [INTRO, "\n".join(described(one) for one in found) + "\n"]
    exact = [
        f"  {one['name']} {one['version']} - https://crates.io/crates/{one['name']}/{one['version']}" for one in is_mpl
    ]
    parts += [MPL + "\n" + "\n".join(exact) + "\n", BUILT_IN + MIT_TERMS, *notices()]
    by_text, without = {}, []
    for one in found:
        name = f"{one['name']} {one['version']}"
        for text in texts(one):
            # The same words with other line breaks are the same license.
            _, names = by_text.setdefault(" ".join(text.split()), (text, []))
            if name not in names:
                names.append(name)
        if not license_files(one):
            without.append(one)
    if without:
        lines = [f"{described(one)}\n    by {', '.join(one['authors']) or 'its contributors'}" for one in without]
        head = "WITHOUT A LICENSE FILE OF THEIR OWN\n\nThese only name their license. The terms of MIT are above.\n\n"
        parts.append(head + "\n".join(lines) + "\n")
    parts += [f"{', '.join(names)}\n\n{text}\n" for text, names in by_text.values()]
    return f"\n{LINE}\n\n".join(parts)


def main():
    """Write the file, or compare it."""
    text = whole()
    if "--check" in sys.argv[1:]:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            sys.exit(f"{OUT.name} is not up to date. Run: python tools/third-party-licenses.py")
        print(f"{OUT.name} is up to date.")
        return
    OUT.write_text(text, encoding="utf-8", newline="\n")
    print(f"Wrote {OUT.name}")


if __name__ == "__main__":
    main()
