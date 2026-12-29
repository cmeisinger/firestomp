"""Tries pi/update.py on a pretend Raspberry Pi in a folder. Nothing goes online, and nothing is installed."""

import contextlib
import hashlib
import importlib.util
import io
import json
import os
import shutil
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPT = Path(__file__).parent.parent / "pi" / "update.py"
SPEC = importlib.util.spec_from_file_location("update", SCRIPT)
update = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(update)


def package(version, commit="abc1234", more=None):
    """The files of a package, with their list."""
    files = {name: name.encode() for name in [*update.ELSEWHERE, "install.sh", "firewalker", "photos/a.jpg"]}
    files["VERSION"] = f"{version} {commit}\n".encode()
    files.update(more or {})
    sums = "".join(f"{hashlib.sha256(files[name]).hexdigest()}  {name}\n" for name in sorted(files))
    return {**files, "SHA256SUMS": sums.encode()}


def packed(files, change=None):
    """The same as a .tar.gz. `change` can add what does not belong there."""
    made = io.BytesIO()
    with tarfile.open(fileobj=made, mode="w:gz") as archive:
        for name, content in files.items():
            entry = tarfile.TarInfo(f"firewalker/{name}")
            entry.size = len(content)
            archive.addfile(entry, io.BytesIO(content))
        if change:
            archive.addfile(*change)
    return made.getvalue()


class PretendPi(update.Pi):
    """Has a website and an installer of its own, and versions that do not run."""

    def __init__(self, root):
        super().__init__(root, owner=os.getuid() if hasattr(os, "getuid") else 0)
        self.website = {}
        self.broken = set()
        self.asking = set()
        self.runs = ""
        self.installed = []

    def download(self, address, limit):
        """What the pretend website has there."""
        if address not in self.website:
            raise update.NotThere("GitHub does not have it.")
        return self.website[address]

    def publish(self, version, archive, **more):
        """Make this the newest release."""
        digest = "sha256:" + hashlib.sha256(archive).hexdigest()
        name = update.package_for(self.bits())
        release = {"tag_name": f"v{version}", "draft": False, "prerelease": False, "immutable": True,
                   "assets": [{"name": name, "digest": digest}], **more}
        self.website[update.NEWEST] = json.dumps(release).encode()
        self.website[f"{update.RELEASED}/v{version}/{name}"] = archive

    def run_installer(self, folder):
        """Do what install.sh does with the files."""
        version, commit = self.version_of(folder)
        self.installed.append(version)
        kept = self.keep / "package"
        if folder != kept:
            shutil.copytree(folder, self.keep / "package.new")
            if kept.exists() and self.version_of(kept) != (version, commit):
                shutil.rmtree(self.keep / "previous", ignore_errors=True)
                kept.rename(self.keep / "previous")
            shutil.rmtree(kept, ignore_errors=True)
            (self.keep / "package.new").rename(kept)
        for name in update.files_in(kept):
            if place := self.place_of(name):
                place.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(kept / name, place)
        self.runs = "" if version in self.broken else commit
        if self.runs:
            (self.keep / "unfinished").unlink(missing_ok=True)
        return bool(self.runs)

    def lock(self):
        """Nobody else is there."""

    def asks_for_files(self):
        """Some versions cannot read them."""
        with mock.patch("subprocess.run", return_value=mock.Mock(returncode=0 if self.runs in self.asking else 1)):
            return super().asks_for_files()

    def running(self):
        """What answers."""
        return self.runs


class Update(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        self.pi = PretendPi(self.root)
        for folder in (self.pi.keep, self.pi.told, self.pi.wish.parent, self.pi.app):
            folder.mkdir(parents=True)
        self.put("1.1.0")

    def put(self, version):
        """Install a version by hand."""
        folder = self.root / "by-hand"
        update.unpack(packed(package(version)), folder)
        self.pi.run_installer(folder)
        shutil.rmtree(folder)
        self.pi.installed.clear()

    def ask(self, words):
        """Leave a wish, have it carried out, and give what came of it."""
        self.pi.wish.write_text(words, encoding="utf8")
        self.pi.carry_out()
        self.assertFalse(self.pi.wish.exists())
        name = "check" if words.startswith("check") else "status"
        told = self.pi.told / name
        return json.loads(told.read_text(encoding="utf8")) if told.exists() else None

    def test_the_project_may_get_another_name(self):
        app = (Path(__file__).resolve().parent.parent / "src" / "releases.rs").read_text(encoding="utf-8")
        self.assertRegex(update.NEWEST, r"^https://api\.github\.com/repositories/\d+/releases/latest$")
        self.assertIn(f'"{update.NEWEST}"', app, "the app and its helper ask at the same place")
        self.assertIn('"--location"', app, "GitHub may say that it is somewhere else")

    def test_the_newest_release_is_installed(self):
        self.pi.publish("1.10.0", packed(package("1.10.0")))
        self.assertEqual(self.ask("update 1.10.0\n")["state"], "done")
        self.assertEqual(self.pi.version_of(self.pi.keep / "package")[0], "1.10.0")
        self.assertEqual(self.pi.version_of(self.pi.keep / "previous")[0], "1.1.0")
        self.assertFalse((self.pi.keep / "coming").exists())
        # Nobody can keep somebody from playing by asking again and again.
        self.assertIn("ten minutes", self.ask("update 1.10.0\n")["words"])
        self.assertEqual(self.pi.installed, ["1.10.0"])

    def test_nothing_else_is_installed(self):
        good = packed(package("1.2.0"))
        self.pi.publish("1.2.0", good)
        self.assertIn("newest", self.ask("update 1.3.0")["words"])
        self.pi.publish("1.0.0", packed(package("1.0.0")))
        self.assertIn("newer", self.ask("update 1.0.0")["words"])
        for more in ({"immutable": False}, {"immutable": None}, {"prerelease": True}, {"assets": []},
                     {"assets": [{"name": update.package_for(64), "digest": None}]},
                     {"assets": [{"name": update.package_for(64), "digest": "sha256:" + "0" * 64}]},
                     {"tag_name": "v1.2"}):
            self.pi.publish("1.2.0", good, **more)
            self.assertEqual(self.ask("update 1.2.0")["state"], "failed", more)
        for answer in (b"<html>", b"[]", b"{}", b"null"):
            self.pi.website[update.NEWEST] = answer
            self.assertEqual(self.ask("update 1.2.0")["state"], "failed", answer)
        self.assertEqual(self.pi.installed, [])

    def test_an_update_is_for_the_same_system(self):
        for start, bits in ((b"\x7fELF\x01", 32), (b"\x7fELF\x02", 64)):
            program = {"firewalker": start + b" and more"}
            self.put("1.1.0")
            (self.pi.keep / "package" / "firewalker").write_bytes(program["firewalker"])
            (self.pi.told / "last").unlink(missing_ok=True)
            self.pi.website.clear()
            self.pi.publish("1.2.0", packed(package("1.2.0", more=program)))
            self.assertEqual([name.rpartition("/")[2] for name in self.pi.website if "download" in name],
                             [f"firewalker-pi-{bits}bit.tar.gz"])
            self.assertEqual(self.ask("update 1.2.0")["state"], "done")
            sums = (self.pi.keep / "package" / "SHA256SUMS").read_bytes()
            self.pi.website[f"{update.RELEASED}/v1.2.0/SHA256SUMS-{bits}bit"] = sums
            self.assertEqual(self.ask("check")["published"], "same")
        # A release that has only the package for the other system.
        self.pi.publish("1.3.0", b"", assets=[{"name": update.package_for(32), "digest": "sha256:" + "0" * 64}])
        (self.pi.told / "last").unlink()
        self.assertEqual(self.ask("update 1.3.0")["state"], "failed")
        self.assertEqual(self.pi.version_of(self.pi.keep / "package")[0], "1.2.0")

    def test_a_package_that_is_not_right_changes_nothing(self):
        plain = package("1.2.0")
        link, device, outside, above = (tarfile.TarInfo(f"firewalker/{name}") for name in ("a", "b", "c", "../../up"))
        link.type, link.linkname = tarfile.SYMTYPE, "/etc/passwd"
        device.type = tarfile.CHRTYPE
        outside.name = "/etc/outside"
        nothing = io.BytesIO()
        wrong = [packed(plain, (entry, nothing)) for entry in (link, device, outside, above)]
        wrong += [packed({**plain, "firewalker": b"swapped"}), packed({**plain, "more": b"added"}),
                  packed(package("1.1.9")), b"no archive", packed(plain)[:-200]]
        for number, archive in enumerate(wrong):
            self.pi.publish("1.2.0", archive)
            self.assertEqual(self.ask("update 1.2.0")["state"], "failed", number)
            self.assertFalse((self.pi.keep / "coming").exists())
        self.assertEqual(self.pi.installed, [])
        self.assertFalse((self.root.parent / "up").exists())

    def test_one_that_does_not_run_goes_back(self):
        self.pi.publish("1.2.0", packed(package("1.2.0", "bad1234")))
        self.pi.broken = {"1.2.0"}
        told = self.ask("update 1.2.0")
        self.assertEqual((told["state"], self.pi.installed), ("back", ["1.2.0", "1.1.0"]))
        self.assertIn("1.1.0 is back", told["words"])
        self.assertEqual(self.pi.version_of(self.pi.keep / "package")[0], "1.1.0")
        # Without Line 6's files, every version asks for them. That is no mistake.
        (self.pi.told / "last").unlink()
        self.pi.broken, self.pi.asking = set(), {"bad1234"}
        self.assertEqual(self.ask("update 1.2.0")["state"], "done")
        self.put("1.1.0")
        # It is one if they are there and it cannot read them any more, but not if the one before could not either.
        (self.pi.app / "line6-data").mkdir()
        (self.pi.app / "line6-data" / "HX_ModelCatalog.json").touch()
        (self.pi.told / "last").unlink()
        self.pi.broken, self.pi.asking = set(), {"bad1234"}
        self.assertEqual(self.ask("update 1.2.0")["state"], "back")
        (self.pi.told / "last").unlink()
        self.pi.asking = {"bad1234", "abc1234"}
        self.assertEqual(self.ask("update 1.2.0")["state"], "done")
        self.put("1.1.0")
        self.pi.asking = set()
        # If the old one does not run either, that is said, and it ends there.
        (self.pi.told / "last").unlink()
        self.pi.broken = {"1.2.0", "1.1.0"}
        self.assertIn("Neither", self.ask("update 1.2.0")["words"])
        self.assertEqual(self.pi.installed, ["1.2.0", "1.1.0"])

    def test_a_new_copy_that_cannot_be_read_goes_back_too(self):
        self.pi.publish("1.2.0", packed(package("1.2.0", "bad1234")))
        install = self.pi.run_installer

        def full_card(folder):
            """The first time, the new version's files are not all there."""
            is_first = not self.pi.installed
            is_done = install(folder)
            if is_first:
                (self.pi.keep / "package/VERSION").unlink()
                return False
            return is_done

        with mock.patch.object(self.pi, "run_installer", full_card):
            self.assertEqual(self.ask("update 1.2.0")["state"], "back")
        self.assertEqual(self.pi.version_of(self.pi.keep / "package")[0], "1.1.0")

    def test_what_was_cut_off_is_finished(self):
        (self.pi.keep / "unfinished").touch()
        (self.pi.app / "firewalker").write_bytes(b"half")
        (self.pi.keep / "package").rename(self.pi.keep / "package.new")
        self.pi.carry_out()
        self.assertEqual((self.pi.app / "firewalker").read_bytes(), b"firewalker")
        # The new one did not run, and the power went when the good one was about to take its place again.
        self.pi.broken = {"1.2.0"}
        self.put("1.2.0")
        shutil.rmtree(self.pi.keep / "previous")
        update.unpack(packed(package("1.1.0")), self.pi.keep / "package.new")
        (self.pi.keep / "unfinished").touch()
        self.pi.carry_out()
        self.assertEqual((self.pi.installed, self.pi.runs), (["1.1.0"], "abc1234"))
        # Half of one counts for nothing.
        update.unpack(packed(package("1.3.0")), self.pi.keep / "package.new")
        (self.pi.keep / "package.new/firewalker").unlink()
        (self.pi.keep / "unfinished").touch()
        self.pi.carry_out()
        self.assertEqual(self.pi.installed, ["1.1.0", "1.1.0"])
        self.assertFalse((self.pi.keep / "package.new").exists())
        # The same version once more, and the power went while the old copy of it was removed.
        self.put("1.4.0")
        update.unpack(packed(package("1.4.0")), self.pi.keep / "package.new")
        (self.pi.keep / "package/firewalker").unlink()
        (self.pi.keep / "unfinished").touch()
        self.pi.carry_out()
        self.assertEqual(self.pi.version_of(self.pi.keep / "previous")[0], "1.1.0")
        self.assertEqual(self.pi.unlike(self.pi.keep / "package", self.pi.keep / "package"), [])
        shutil.rmtree(self.pi.keep / "previous", ignore_errors=True)
        # Not at every start again, if root's own copy is broken as well.
        self.pi.installed.clear()
        (self.pi.keep / "unfinished").touch()
        (self.pi.keep / "package" / "firewalker").write_bytes(b"half")
        self.pi.carry_out()
        self.pi.carry_out()
        self.assertEqual(self.pi.installed, [])
        self.assertIn("cut off", json.loads((self.pi.told / "status").read_text(encoding="utf8"))["words"])

    def test_a_version_that_does_not_run_goes_back_after_a_power_cut_too(self):
        self.pi.broken = {"1.2.0"}
        self.put("1.2.0")
        (self.pi.keep / "unfinished").touch()
        self.pi.carry_out()
        told = json.loads((self.pi.told / "status").read_text(encoding="utf8"))
        self.assertEqual((told["state"], self.pi.installed), ("back", ["1.2.0", "1.1.0"]))
        self.assertFalse((self.pi.keep / "unfinished").exists())
        # And if neither runs, it ends there.
        self.pi.broken = {"1.2.0", "1.1.0"}
        (self.pi.keep / "unfinished").touch()
        self.pi.carry_out()
        self.assertFalse((self.pi.keep / "unfinished").exists())

    def test_whatever_goes_wrong_is_told(self):
        self.pi.website[update.NEWEST] = b"[" * 200_000
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(self.ask("update 1.2.0")["state"], "failed")
            with mock.patch.object(self.pi, "published", side_effect=RuntimeError):
                self.assertIsNone(self.ask("check")["version"])

    def test_a_wish_can_be_anything(self):
        for words in ("", "update", "update 1.2", "update 1.2.0 x", "update ../1.2.0", "rm -rf /", "x" * 5000, "\0"):
            self.assertIsNone(self.ask(words), words[:20])
        self.pi.wish.mkdir()
        (self.pi.wish / "in the way").touch()
        with contextlib.suppress(PermissionError):  # Windows does not open folders
            self.pi.carry_out()
        self.assertFalse(self.pi.wish.exists())
        # One that cannot be taken is thrown away.
        self.pi.wish.write_text("check", encoding="utf8")
        with mock.patch.object(Path, "replace", side_effect=OSError("another disk")), \
                contextlib.redirect_stderr(io.StringIO()):
            self.pi.carry_out()
        self.assertFalse(self.pi.wish.exists())
        self.assertFalse((self.pi.told / "check").exists())
        self.assertEqual(self.ask("check")["version"], "1.1.0")

    def test_the_check_finds_what_is_not_as_it_was(self):
        sums = (self.pi.keep / "package" / "SHA256SUMS").read_bytes()
        self.pi.website[f"{update.RELEASED}/v1.1.0/SHA256SUMS-64bit"] = sums
        found = self.ask("check")
        self.assertEqual([found[kind] for kind in update.HEADINGS], [[], [], [], []])
        self.assertEqual((found["published"], found["files"]), ("same", len(sums.splitlines())))
        self.assertTrue(update.in_words(found)[1])

        (self.pi.app / "firewalker").write_bytes(b"swapped")
        (self.pi.app / "photos/a.jpg").unlink()
        (self.pi.app / "photos/b.jpg").touch()
        (self.root / "etc/systemd/system/firewalker.service").write_bytes(b"User=root")
        extra = self.root / "etc/systemd/system/firewalker.service.d"
        extra.mkdir()
        (extra / "ports.conf").touch()
        (extra / "mine.conf").touch()
        (self.pi.keep / "package/install.sh").write_bytes(b"swapped")
        # What the app keeps is somebody's own.
        (self.pi.app / "favorites.json").touch()
        self.pi.website.clear()
        found = self.ask("check")
        self.assertEqual(found["changed"], ["firewalker", "firewalker.service", "root's copy of install.sh"])
        self.assertEqual(found["missing"], ["photos/a.jpg"])
        self.assertEqual(found["unknown"], ["photos/b.jpg", "etc/systemd/system/firewalker.service.d/mine.conf"])
        self.assertEqual(found["published"], "none")
        text, is_well = update.in_words(found)
        self.assertFalse(is_well)
        self.assertIn("Missing:\n  photos/a.jpg", text)

    def test_every_file_of_the_package_has_its_place(self):
        """What the installer puts elsewhere is what the check looks for there."""
        packs = (SCRIPT.parent / "pack.sh").read_text(encoding="utf8")
        installs = (SCRIPT.parent / "install.sh").read_text(encoding="utf8")
        for name in update.ELSEWHERE:
            self.assertIn(f"pi/{name}", packs)
            self.assertIn(name, installs)
        for name in update.ONLY_KEPT - {"VERSION", "SHA256SUMS"}:
            self.assertIn(f"pi/{name}", packs)


if __name__ == "__main__":
    unittest.main()
