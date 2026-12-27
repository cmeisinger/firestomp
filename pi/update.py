"""Installs a newer Firewalker on the Raspberry Pi when somebody asks for it in the app, and checks what is installed.

    sudo python3 -I /usr/local/lib/firewalker/update.py verify

firewalker-update.service runs `carry-out` as root. The app may not change its own program: it leaves a wish, and this
carries it out. Whatever the wish says, only the newest release of Firewalker itself can be installed, never an older
one. Nothing in the app's folder is run or believed here, as the app can write there.
"""

import hashlib
import io
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import time
from pathlib import Path, PurePosixPath

PROJECT = "cmeisinger/firestomp"
NEWEST = f"https://api.github.com/repos/{PROJECT}/releases/latest"
RELEASED = f"https://github.com/{PROJECT}/releases/download"
PACKAGE = "firewalker-pi.tar.gz"
SUMS = "SHA256SUMS"

MEGABYTE = 1024 * 1024
LARGEST_PACKAGE = 100 * MEGABYTE
LARGEST_UNPACKED = 400 * MEGABYTE
MOST_FILES = 10_000
# In seconds. So long after an update nobody can have another one, or it could keep somebody from playing.
PAUSE = 600

# These stay in root's own copy of the package. All else goes to the app, unless it is in ELSEWHERE.
ONLY_KEPT = {"install.sh", "https.sh", "ports.sh", "quick.sh", "VERSION", SUMS}
ELSEWHERE = {
    "firewalker.service": "etc/systemd/system",
    "firewalker-wifi.service": "etc/systemd/system",
    "firewalker-update.service": "etc/systemd/system",
    "firewalker-update.path": "etc/systemd/system",
    "70-firewalker.rules": "etc/udev/rules.d",
    "wifi.sh": "usr/local/lib/firewalker",
    "update.py": "usr/local/lib/firewalker",
}


class Problem(Exception):
    """Why something could not be done, in words for the app."""


class NotThere(Problem):
    """The website answers, but does not have that."""


def download(address, limit):
    """What is at an address, if it is not more than that."""
    command = ["curl", "-q", "--silent", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https"]
    command += ["--max-time", "600", "--connect-timeout", "20", "--max-filesize", str(limit), address]
    with subprocess.Popen(command, stdout=subprocess.PIPE) as curl:
        found = curl.stdout.read(limit + 1)
        if len(found) > limit:
            curl.kill()
            raise Problem("The download is larger than it can be.")
    if curl.returncode == 22:
        raise NotThere("GitHub does not have it.")
    if curl.returncode:
        raise Problem("GitHub could not be reached. Is the Pi online?")
    return found


def numbers(version):
    """A version to compare, such as (1, 10, 0). None if it is not like that."""
    if re.fullmatch(r"\d{1,4}\.\d{1,4}\.\d{1,4}", version, re.ASCII) is None:
        return None
    return tuple(int(part) for part in version.split("."))


def newest_release(answer):
    """The version that GitHub calls the newest, and the SHA-256 of its package."""
    try:
        release = json.loads(answer)
        version = release["tag_name"].removeprefix("v")
        digests = [asset["digest"] for asset in release["assets"] if asset["name"] == PACKAGE]
        # Such a release can no longer be changed by anybody, so it is still what was published.
        is_fixed = release["immutable"] is True and not release["draft"] and not release["prerelease"]
    except (ValueError, KeyError, TypeError, AttributeError) as error:
        raise Problem("GitHub's answer makes no sense.") from error
    if numbers(version) is None or not is_fixed or len(digests) != 1:
        raise Problem("The newest release is not one that can be installed from here.")
    if re.fullmatch(r"sha256:[0-9a-f]{64}", str(digests[0]), re.ASCII) is None:
        raise Problem("GitHub does not say how to check the newest release.")
    return version, digests[0].removeprefix("sha256:")


def unpack(package, folder):
    """Put a package into a folder that is not there yet. Only plain files, and none outside of it."""
    folder.mkdir(mode=0o700)
    size = 0
    with tarfile.open(fileobj=io.BytesIO(package), mode="r:gz") as archive:
        for count, entry in enumerate(archive):
            path = PurePosixPath(entry.name)
            inside = path.parts[1:]
            if count >= MOST_FILES or not path.parts or path.parts[0] != "firewalker" or ".." in path.parts:
                raise Problem("The package has something in it that does not belong there.")
            if entry.isdir():
                folder.joinpath(*inside).mkdir(parents=True, exist_ok=True)
                continue
            size += entry.size
            if not entry.isreg() or not inside or size > LARGEST_UNPACKED:
                raise Problem("The package has something in it that does not belong there.")
            file = folder.joinpath(*inside)
            file.parent.mkdir(parents=True, exist_ok=True)
            with archive.extractfile(entry) as packed, open(file, "xb") as plain:
                shutil.copyfileobj(packed, plain)
            file.chmod(0o755 if entry.mode & 0o100 else 0o644)


def listed(text):
    """What a SHA256SUMS says: {file: its SHA-256}."""
    found = {}
    for line in text.splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  (.+)", line)
        if match is None or PurePosixPath(match[2]).is_absolute() or ".." in PurePosixPath(match[2]).parts:
            raise Problem("The list of checksums makes no sense.")
        found[match[2]] = match[1]
    return found


def sum_of(path):
    """The SHA-256 of a plain file. None if there is none, or something else."""
    try:
        opened = os.open(path, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
                         | getattr(os, "O_BINARY", 0))
    except OSError:
        return None
    with open(opened, "rb") as file:
        if not stat.S_ISREG(os.fstat(opened).st_mode):
            return None
        sha = hashlib.sha256()
        while part := file.read(MEGABYTE):
            sha.update(part)
        return sha.hexdigest()


def files_in(folder):
    """Everything in a folder and those in it, with / between the names. Links count as files."""
    found = []
    for place, folders, files in os.walk(folder):
        links = [name for name in folders if Path(place, name).is_symlink()]
        found += [Path(place, name).relative_to(folder).as_posix() for name in files + links]
    return sorted(found)


class Pi:
    """The computer that this runs on. Tests have a pretend one in a folder."""

    def __init__(self, root="/", owner=0):
        self.root = Path(root)
        self.owner = owner
        self.app = self.root / "opt/firewalker"
        self.keep = self.root / "usr/local/lib/firewalker"
        self.wish = self.root / "run/firewalker/update"
        self.told = self.root / "run/firewalker-update"

    def download(self, address, limit):
        """What is at an address."""
        return download(address, limit)

    def run_installer(self, folder):
        """Whether the package in this folder installs itself."""
        return subprocess.run(["sh", str(folder / "install.sh")], timeout=1500, check=False).returncode == 0

    def running(self):
        """The commit that the app which answers was built from, once it does."""
        for _ in range(20):
            command = ["curl", "-q", "--silent", "--fail", "--max-time", "2", "http://127.0.0.1/build"]
            answer = subprocess.run(command, stdout=subprocess.PIPE, check=False)
            if answer.returncode == 0:
                return answer.stdout.decode("ascii", "replace").strip()
            time.sleep(1)
        return ""

    def tell(self, name, what):
        """Leave something for the app to read."""
        new = self.told / f"{name}.new"
        new.write_text(json.dumps({**what, "at": int(time.time())}), encoding="utf-8")
        new.chmod(0o644)
        new.replace(self.told / name)

    def version_of(self, folder):
        """The number and commit of a package, such as ("1.2.0", "a1b2c3d")."""
        try:
            version, commit = (folder / "VERSION").read_text(encoding="ascii").split()
        except (OSError, ValueError):
            return None
        return (version, commit) if numbers(version) else None

    def take_wish(self):
        """The words of the app's wish, which is gone then. The app can put anything there."""
        taken = self.told / "taken"
        if taken.is_dir() and not taken.is_symlink():
            shutil.rmtree(taken)
        else:
            taken.unlink(missing_ok=True)
        try:
            # From here on, the app cannot change it any more.
            self.wish.replace(taken)
        except FileNotFoundError:
            return None
        except OSError as error:
            # Gone it has to be, or it would come again and again.
            if self.wish.is_dir() and not self.wish.is_symlink():
                shutil.rmtree(self.wish, ignore_errors=True)
            else:
                self.wish.unlink(missing_ok=True)
            print(f"The wish could not be taken: {error}", file=sys.stderr)
            return []
        try:
            opened = os.open(taken, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))
            with open(opened, "rb") as file:
                is_plain = stat.S_ISREG(os.fstat(opened).st_mode)
                return file.read(200).decode("ascii", "replace").split() if is_plain else []
        except OSError:
            return []

    def carry_out(self):
        """Finish what was cut off, and then do what the app wants."""
        self.finish()
        words = self.take_wish()
        if words is None:
            return
        if words == ["check"]:
            self.tell("check", self.check())
        elif len(words) == 2 and words[0] == "update" and numbers(words[1]):
            self.tell("status", {"state": "working", "version": words[1]})
            try:
                self.tell("status", self.update(words[1]))
            except Problem as problem:
                self.tell("status", {"state": "failed", "version": words[1], "words": str(problem)})
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                print(error, file=sys.stderr)
                text = "Something went wrong. The log of firewalker-update says more."
                self.tell("status", {"state": "failed", "version": words[1], "words": text})

    def update(self, wanted):
        """Install this version, if it is the newest one. Says what came of it."""
        last = self.told / "last"
        if last.exists() and time.monotonic() - float(last.read_text(encoding="ascii")) < PAUSE:
            raise Problem("Something was installed just now. Wait ten minutes.")
        version, digest = newest_release(self.download(NEWEST, 4 * MEGABYTE))
        if version != wanted:
            raise Problem(f"{version} is the newest version by now. Look again.")
        have = self.version_of(self.keep / "package")
        if have and numbers(version) < numbers(have[0]):
            raise Problem("What is installed is newer than that.")
        package = self.download(f"{RELEASED}/v{version}/{PACKAGE}", LARGEST_PACKAGE)
        if hashlib.sha256(package).hexdigest() != digest:
            raise Problem("The download is damaged. Try again.")
        coming = self.keep / "coming"
        shutil.rmtree(coming, ignore_errors=True)
        try:
            try:
                unpack(package, coming)
            except (tarfile.TarError, EOFError, OSError) as error:
                raise Problem("The package could not be unpacked. Is the card full?") from error
            if self.unlike(coming, coming) or (self.version_of(coming) or [None])[0] != version:
                raise Problem("The package is not what it says.")
            last.write_text(str(time.monotonic()), encoding="ascii")
            return self.install(coming)
        finally:
            shutil.rmtree(coming, ignore_errors=True)

    def install(self, folder):
        """Install a package that was checked. If it does not run, the one before comes back."""
        version, commit = self.version_of(folder)
        before = self.version_of(self.keep / "package")
        try:
            is_installed = self.run_installer(folder)
        except subprocess.TimeoutExpired:
            is_installed = False
        if is_installed and self.running() == commit:
            return {"state": "done", "version": version}
        previous = self.keep / "previous"
        is_replaced = self.version_of(self.keep / "package") == (version, commit)
        if before is None or before == (version, commit) or not is_replaced or self.version_of(previous) != before:
            raise Problem(f"Version {version} could not be installed. The log of firewalker-update says more.")
        # Only once, and only to the one that was replaced just now.
        is_back = self.run_installer(previous) and self.running() == before[1]
        if not is_back:
            raise Problem(f"Neither version {version} nor {before[0]} runs. The log of firewalker says more.")
        return {"state": "back", "version": version, "words": f"Version {version} did not run, so {before[0]} is back."}

    def finish(self):
        """If the Pi was switched off in the middle of an update, do it again from root's copy, which is whole."""
        package, coming = self.keep / "package", self.keep / "package.new"
        if not package.exists() and coming.exists():
            coming.rename(package)
        if not (self.keep / "unfinished").exists():
            return
        version, commit = self.version_of(package) or ("", "")
        is_fine = version and not self.unlike(package, package)
        if is_fine and self.run_installer(package) and self.running() == commit:
            self.tell("status", {"state": "done", "version": version})
        else:
            # Not at every start again.
            (self.keep / "unfinished").unlink(missing_ok=True)
            words = "An update was cut off and could not be finished. Install it again."
            self.tell("status", {"state": "failed", "version": version, "words": words})

    def unlike(self, folder, package):
        """The files in a folder that are not as the list in a package says, or that it does not know."""
        try:
            sums = listed((package / SUMS).read_text(encoding="utf-8"))
        except (OSError, UnicodeDecodeError):
            return [SUMS]
        there = set(files_in(folder)) - {SUMS}
        return sorted({name for name, right in sums.items() if sum_of(folder / name) != right} | (there - set(sums)))

    def place_of(self, name):
        """Where a file of the package is installed. None if it is only in root's copy."""
        if name in ONLY_KEPT:
            return None
        return self.root / ELSEWHERE[name] / name if name in ELSEWHERE else self.app / name

    def check(self):
        """Compare everything that was installed with the list it came with, and that list with the published one."""
        package = self.keep / "package"
        version = self.version_of(package)
        try:
            text = (package / SUMS).read_text(encoding="utf-8")
            sums = listed(text)
        except (OSError, UnicodeDecodeError, Problem):
            version = None
        if version is None:
            return {"version": None, "files": 0, "changed": [], "missing": [], "unknown": [], "rights": [],
                    "published": "unknown"}
        found = {"changed": [], "missing": [], "unknown": [], "rights": []}
        for name, right in sums.items():
            place = self.place_of(name)
            if place is None:
                continue
            if not os.path.lexists(place):
                found["missing"].append(name)
                continue
            if sum_of(place) != right:
                found["changed"].append(name)
            about = os.lstat(place)
            if os.name == "posix" and (about.st_uid != self.owner or about.st_mode & 0o022):
                found["rights"].append(name)
        found["changed"] += [f"root's copy of {name}" for name in self.unlike(package, package)]
        for folder in {name.split("/")[0] for name in sums if "/" in name}:
            names = {f"{folder}/{name}" for name in files_in(self.app / folder)}
            found["unknown"] += sorted(names - set(sums))
        # These can change how the services run, while every file is as it should be.
        units = self.root / "etc/systemd/system"
        extra = {path.relative_to(self.root).as_posix() for path in units.glob("firewalker*.d/*")}
        found["unknown"] += sorted(extra - {"etc/systemd/system/firewalker.service.d/ports.conf"})
        return {"version": version[0], "commit": version[1], "files": len(sums), **found,
                "published": self.published(version[0], text)}

    def published(self, version, text):
        """How the list compares with the one that was published with that version."""
        try:
            theirs = self.download(f"{RELEASED}/v{version}/{SUMS}", MEGABYTE)
        except NotThere:
            return "none"
        except Problem:
            return "unknown"
        return "same" if theirs == text.encode("utf-8") else "other"


PUBLISHED = {
    "same": "The list of checksums is the one that was published with this version.",
    "other": "The list of checksums is not the published one. That is right for a version built between releases.",
    "none": "No list of checksums was published for this version.",
    "unknown": "The published list of checksums could not be looked up.",
}
HEADINGS = {
    "changed": "Not as they were installed",
    "missing": "Missing",
    "unknown": "Not from Firewalker",
    "rights": "Others than root could change them",
}


def in_words(found):
    """What a check found, for somebody at the Pi, and whether all is well."""
    if found["version"] is None:
        return "There is no list of what was installed. Install Firewalker again, and then check.", False
    lines = [f"Firewalker {found['version']}, build {found['commit']}: {found['files']} files."]
    for kind, heading in HEADINGS.items():
        lines += [f"{heading}:", *(f"  {name}" for name in found[kind])] if found[kind] else []
    is_well = not any(found[kind] for kind in HEADINGS)
    if is_well:
        lines.append("All of them are as they were installed.")
    lines.append(PUBLISHED[found["published"]])
    lines.append("This finds damage and updates that were cut off. It cannot rule out that somebody took over the Pi.")
    return "\n".join(lines), is_well


def main(words):
    """Do what the command line says."""
    pi = Pi()
    if words not in (["verify"], ["carry-out"]):
        sys.exit(__doc__)
    if os.geteuid() != 0:
        sys.exit("Run it with sudo.")
    if words == ["carry-out"]:
        pi.carry_out()
        return
    text, is_well = in_words(pi.check())
    print(text)
    sys.exit(0 if is_well else 1)


if __name__ == "__main__":
    main(sys.argv[1:])
