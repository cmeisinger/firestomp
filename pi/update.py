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

PROJECT = "cmeisinger/firewalker"
# By its number, which stays the same if the project gets another name. The downloads are then somewhere else,
# and GitHub says where.
NEWEST = "https://api.github.com/repositories/1514092640/releases/latest"
RELEASED = f"https://github.com/{PROJECT}/releases/download"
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


# What a check says if there is nothing to compare with.
NOT_CHECKED = {"version": None, "files": 0, "changed": [], "missing": [], "unknown": [], "rights": [],
               "published": "unknown"}


class Problem(Exception):
    """Why something could not be done, in words for the app."""


class NotThere(Problem):
    """The website answers, but does not have that."""


def download(address, limit):
    """What is at an address, if it is not more than that."""
    command = ["curl", "-q", "--silent", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https"]
    command += ["--max-time", "600", "--connect-timeout", "20", "--max-filesize", str(limit)]
    # Its answer's number comes last, to tell "there is none" from other trouble.
    command += ["--write-out", "%{http_code}", address]
    with subprocess.Popen(command, stdout=subprocess.PIPE) as curl:
        found = curl.stdout.read(limit + 4)
        if len(found) > limit + 3:
            curl.kill()
            raise Problem("The download is larger than it can be.")
    if curl.returncode == 22 and found[-3:] == b"404":
        raise NotThere("GitHub does not have it.")
    if curl.returncode:
        raise Problem("GitHub could not be reached. Is the Pi online?")
    return found[:-3]


def numbers(version):
    """A version to compare, such as (1, 10, 0). None if it is not like that."""
    if re.fullmatch(r"\d{1,4}\.\d{1,4}\.\d{1,4}", version, re.ASCII) is None:
        return None
    return tuple(int(part) for part in version.split("."))


def package_for(bits):
    """What the package for a system with so many bits is called in a release."""
    return f"firewalker-pi-{bits}bit.tar.gz"


def sums_for(bits):
    """What the list of checksums of that package is called beside it."""
    return f"{SUMS}-{bits}bit"


def newest_release(answer, package):
    """The version that GitHub calls the newest, and the SHA-256 of its package."""
    try:
        release = json.loads(answer)
        version = release["tag_name"].removeprefix("v")
        digests = [asset["digest"] for asset in release["assets"] if asset["name"] == package]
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


def sum_of(path, size=None):
    """The SHA-256 of a plain file. None if there is none, or something else, or not of that size."""
    try:
        opened = os.open(path, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
                         | getattr(os, "O_BINARY", 0))
    except OSError:
        return None
    with open(opened, "rb") as file:
        about = os.fstat(opened)
        if not stat.S_ISREG(about.st_mode) or size not in (None, about.st_size):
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
        """Whether the package in this folder installs itself, in the time that it has."""
        has_lock = {**os.environ, "FIREWALKER_HAS_LOCK": "yes"}
        try:
            command = ["sh", str(folder / "install.sh")]
            return subprocess.run(command, timeout=1300, check=False, env=has_lock).returncode == 0
        except (OSError, subprocess.SubprocessError) as error:
            print(error, file=sys.stderr)
            return False

    def lock(self):
        """Wait until nobody else installs anything. It holds until this program ends."""
        import fcntl  # here, as Windows has none, and the tests run there too
        self.locked = open(self.root / "run/firewalker-install.lock", "w", encoding="ascii")
        fcntl.flock(self.locked, fcntl.LOCK_EX)

    def running(self):
        """The commit that the app which answers was built from, once it does."""
        for _ in range(20):
            command = ["curl", "-q", "--silent", "--fail", "--max-time", "2", "http://127.0.0.1/build"]
            answer = subprocess.run(command, stdout=subprocess.PIPE, check=False)
            if answer.returncode == 0:
                return answer.stdout.decode("ascii", "replace").strip()
            time.sleep(1)
        return ""

    def asks_for_files(self):
        """Whether the page for Line 6's files is there in place of the app, although they are there."""
        if not (self.app / "line6-data" / "HX_ModelCatalog.json").is_file():
            return False
        command = ["curl", "-q", "--silent", "--fail", "--max-time", "5", "http://127.0.0.1/line6"]
        return subprocess.run(command, stdout=subprocess.DEVNULL, check=False).returncode == 0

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
        self.lock()
        self.finish()
        words = self.take_wish()
        if words is None:
            return
        if words == ["check"]:
            try:
                self.tell("check", self.check())
            except Exception as error:  # whatever it is, somebody waits for an answer
                print(repr(error), file=sys.stderr)
                self.tell("check", NOT_CHECKED)
        elif len(words) == 2 and words[0] == "update" and numbers(words[1]):
            self.tell("status", {"state": "working", "version": words[1]})
            try:
                self.tell("status", self.update(words[1]))
            except Problem as problem:
                self.tell("status", {"state": "failed", "version": words[1], "words": str(problem)})
            except Exception as error:  # as above
                print(repr(error), file=sys.stderr)
                text = "Something went wrong. The log of firewalker-update says more."
                self.tell("status", {"state": "failed", "version": words[1], "words": text})

    def bits(self):
        """Which of the two packages is installed, 64 or 32. An update is always of the same kind."""
        try:
            with (self.keep / "package" / "firewalker").open("rb") as program:
                start = program.read(5)
        except OSError:
            start = b""
        return 32 if start == b"\x7fELF\x01" else 64

    def update(self, wanted):
        """Install this version, if it is the newest one. Says what came of it."""
        last = self.told / "last"
        if last.exists() and time.monotonic() - float(last.read_text(encoding="ascii")) < PAUSE:
            raise Problem("Something was installed just now. Wait ten minutes.")
        name = package_for(self.bits())
        version, digest = newest_release(self.download(NEWEST, 4 * MEGABYTE), name)
        if version != wanted:
            raise Problem(f"{version} is the newest version by now. Look again.")
        have = self.version_of(self.keep / "package")
        if have and numbers(version) < numbers(have[0]):
            raise Problem("What is installed is newer than that.")
        package = self.download(f"{RELEASED}/v{version}/{name}", LARGEST_PACKAGE)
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
        version = self.version_of(folder)[0]
        before = self.version_of(self.keep / "package")
        did_ask = self.asks_for_files()
        # One that can no longer read Line 6's files does not run either.
        if self.brings_up(folder) and (did_ask or not self.asks_for_files()):
            return {"state": "done", "version": version}
        previous = self.keep / "previous"
        is_replaced = self.version_of(self.keep / "package") != before
        if before is None or not is_replaced or self.version_of(previous) != before:
            raise Problem(f"Version {version} could not be installed. The log of firewalker-update says more.")
        # Only once, and only to the one that was replaced just now. That needs the room of the other.
        shutil.rmtree(folder, ignore_errors=True)
        if not self.brings_up(previous):
            raise Problem(f"Neither version {version} nor {before[0]} runs. The log of firewalker says more.")
        return {"state": "back", "version": version, "words": f"Version {version} did not run, so {before[0]} is back."}

    def brings_up(self, folder):
        """Install the package in this folder, and see whether it is the one that then answers."""
        commit = (self.version_of(folder) or ("", ""))[1]
        return self.run_installer(folder) and self.running() == commit

    def finish(self):
        """If the Pi was switched off in the middle of an update, do it again from root's copy, which is whole.

        The mark for that is only taken away once the app answers. If it does not, the version before has its turn.
        """
        package, previous, coming = (self.keep / name for name in ("package", "previous", "package.new"))
        if not (self.keep / "unfinished").exists():
            # Half a copy, from before anything was touched, only takes room.
            shutil.rmtree(coming, ignore_errors=True)
            return
        if coming.exists() and not self.unlike(coming, coming):
            # install.sh had only begun to put it in place. On the way back, it is the good one.
            if self.version_of(package) != self.version_of(coming) and not self.unlike(package, package):
                shutil.rmtree(previous, ignore_errors=True)
                package.rename(previous)
            shutil.rmtree(package, ignore_errors=True)
            coming.rename(package)
        shutil.rmtree(coming, ignore_errors=True)
        version = (self.version_of(package) or [""])[0]
        before = (self.version_of(previous) or [""])[0]
        told = {"state": "failed", "version": version,
                "words": "An update was cut off and could not be finished. Install it again."}
        if version and not self.unlike(package, package) and self.brings_up(package):
            told = {"state": "done", "version": version}
        elif before and not self.unlike(previous, previous) and self.brings_up(previous):
            told = {"state": "back", "version": version,
                    "words": f"The update to {version} was cut off and did not run, so {before} is back."}
        # Not at every start again.
        (self.keep / "unfinished").unlink(missing_ok=True)
        self.tell("status", told)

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
            return NOT_CHECKED
        found = {"changed": [], "missing": [], "unknown": [], "rights": []}
        for name, right in sums.items():
            place = self.place_of(name)
            if place is None:
                continue
            if not os.path.lexists(place):
                found["missing"].append(name)
                continue
            # The app could have made it endlessly large.
            kept = package / name
            if sum_of(place, kept.stat().st_size if kept.is_file() else None) != right:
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
            theirs = self.download(f"{RELEASED}/v{version}/{sums_for(self.bits())}", MEGABYTE)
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
