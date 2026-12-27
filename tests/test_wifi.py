"""Runs pi/wifi.sh with pretend network programs: it never touches the network of this computer."""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).parent.parent / "pi" / "wifi.sh"
SHELL = shutil.which("sh")

# Each network that is near lets this password in. What is connected is in files: `wlan0` and `fwap0`.
NMCLI = r"""#!/bin/sh
cd "$WIFI_ROOT/net" || exit 1
echo "nmcli $*" >>log
all="$*"
last=
for one in "$@"; do last=$one; done
case $all in
    *"GENERAL.STATE device show"*) [ -s "$last" ] && echo "100 (connected)" || echo "30 (disconnected)" ;;
    *"GENERAL.CONNECTION device show"*)
        [ "$(cat "$last" 2>/dev/null)" != joined ] || echo firewalker-joined ;;
    *"GENERAL.CON-UUID device show"*) cat "$last" 2>/dev/null ;;
    *"connection show") printf 'home-1:802-11-wireless:Ours\nown-1:802-11-wireless:firewalker-own\nx:loopback:lo\n' ;;
    *"802-11-wireless.ssid connection show home-1") echo "Our: network" ;;
    *"802-11-wireless.ssid connection show firewalker-own") echo Firewalker ;;
    *"802-11-wireless.ssid connection show firewalker-joined") cat joining ;;
    *"device wifi list"*) cat near ;;
    *"device disconnect wlan0") rm -f wlan0 ;;
    *"connection up home-1") [ -e home-is-near ] && echo home-1 >wlan0 ;;
    *"connection up firewalker-own") [ -e card ] && echo own-1 >fwap0 ;;
    *"connection up firewalker-joined")
        cd "$WIFI_ROOT/run/NetworkManager/system-connections" || exit 1
        grep -q '^psk=right one\\\\$' firewalker-joined.nmconnection && echo joined >"$WIFI_ROOT/net/wlan0" ;;
    *"connection down firewalker-own") rm -f fwap0 ;;
    *"TYPE,STATE device") [ -e cable ] && echo ethernet:connected || echo ethernet:unavailable ;;
esac
"""
IW = r"""#!/bin/sh
cd "$WIFI_ROOT/net" || exit 1
echo "iw $*" >>log
case $* in
    "dev wlan0 link") [ -s wlan0 ] && echo "freq: 2462.0" ;;
    *"interface add"*) [ ! -e no-second-card ] || exit 1; : >card ;;
    *" del") rm -f card fwap0 ;;
    *"station dump") [ -e phone ] && echo "Station 02:00:00:00:00:01" ;;
esac
exit 0
"""
# Time passes at once. After so many waits the program is stopped.
SLEEP = r"""#!/bin/sh
cd "$WIFI_ROOT/net" || exit 1
echo . >>waits
[ "$(wc -l <waits)" -lt "$(cat most)" ] || kill "$PPID"
"""
NEAR = """40:WPA2:Cafe: big
70:WPA2:Cafe: big
90::Open one
55:WPA2 802.1X:Office
60:WPA3:New
99:WPA2:Firewalker
10:WPA2:
"""
NFT = r"""#!/bin/sh
echo "nft $*" >>"$WIFI_ROOT/net/log"
[ "$1" != -f ] || cat >"$WIFI_ROOT/net/door"
"""
IP = r"""#!/bin/sh
cd "$WIFI_ROOT/net" || exit 1
echo "ip $*" >>log
[ ! -e addresses ] || exec cat addresses
case $(cat wlan0 2>/dev/null) in
    home-1) echo '3: wlan0 inet 10.1.2.3/24 x' ;;
    joined) echo '3: wlan0 inet 10.1.2.4/24 x' ;;
esac
[ ! -s fwap0 ] || echo '4: fwap0 inet 10.73.71.1/24 x'
"""
# Starting programs takes long on Windows. There these run only when asked for, and on GitHub each time.
IS_WANTED = os.name != "nt" or "WIFI_TESTS" in os.environ


@unittest.skipUnless(SHELL and IS_WANTED, "set WIFI_TESTS=1 to run them here, with an sh")
class Wifi(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        for folder in ("net", "bin", "run/firewalker", "run/firewalker-wifi"):
            (self.root / folder).mkdir(parents=True)
        programs = {"nmcli": NMCLI, "iw": IW, "sleep": SLEEP, "nft": NFT, "ip": IP}
        for name, text in programs.items():
            path = self.root / "bin" / name
            path.write_text(text, encoding="utf8", newline="\n")
            path.chmod(0o755)
        self.net("near", NEAR)

    def net(self, name, text="yes\n"):
        (self.root / "net" / name).write_text(text, encoding="utf8", newline="\n")

    def has(self, name):
        path = self.root / "net" / name
        return path.exists() and path.read_text(encoding="utf8").strip()

    def watch(self, wish=None, waits=4):
        """Let it run for so many waits, and leave a wish once it has begun."""
        (self.root / "net/log").write_text("", encoding="utf8")
        self.net("most", f"{waits}\n")
        (self.root / "net" / "waits").unlink(missing_ok=True)
        path = os.pathsep.join([str(self.root / "bin"), os.environ["PATH"]])
        started = f'PATH="$(cd "$1" && pwd):$PATH" exec sh "$2" watch'
        if wish:
            # It takes no notice of a wish from before, so the first wait leaves this one.
            self.net("wish", wish)
            self.at_wait(1, 'mv -f wish "$WIFI_ROOT/run/firewalker/wifi"')
        root = self.root.as_posix()
        settings = {"PATH": path, "WIFI_ROOT": root, "WIFI_PATIENCE": "9", "WIFI_LOOK_AGAIN": "9"}
        subprocess.run([SHELL, "-c", started, "sh", f"{root}/bin", SCRIPT.as_posix()], check=False, timeout=60,
                       env={**os.environ, **settings}, capture_output=True)
        lines = (self.root / "run/firewalker-wifi/status").read_text(encoding="utf8").splitlines()
        return dict(line.split("=", 1) for line in lines)

    def at_wait(self, number, what):
        """Have something happen while it waits for the so manieth time."""
        with (self.root / "bin" / "sleep").open("a", encoding="utf8", newline="\n") as sleep:
            sleep.write(f'[ "$(wc -l <waits)" -ne {number} ] || {{ {what}; }} || true\n')

    def on_its_own(self):
        self.net("fwap0", "own-1\n")
        self.net("card", "")
        near = self.root / "run/firewalker-wifi/networks"
        near.write_text("70\tpsk\tCafe: big\n60\tsae\tNew\n", encoding="utf8", newline="\n")

    def test_at_home_nothing_happens(self):
        self.net("wlan0", "home-1\n")
        status = self.watch(waits=6)
        self.assertEqual((status["now"], status["home"], status["own"]), ("home", "Our: network", "Firewalker"))
        self.assertNotIn(" up ", self.has("log"))

    def test_it_asks_little_while_nothing_changes(self):
        self.net("wlan0", "home-1\n")
        self.watch(waits=1)
        once = self.has("log").count("nmcli ")
        self.assertGreater(once, 0)
        self.watch(waits=9)
        self.assertEqual(self.has("log").count("nmcli "), once)
        self.watch(waits=12)
        self.assertGreater(self.has("log").count("nmcli "), once, "now and then it looks again")

    def test_with_a_cable_it_asks_little_too(self):
        self.net("cable")
        self.watch(waits=1)
        once = self.has("log").count("nmcli ")
        self.watch(waits=9)
        self.assertEqual(self.has("log").count("nmcli "), once)

    def test_a_wish_counts_for_how_things_are_now(self):
        self.on_its_own()
        self.net("addresses", "the same as before\n")
        self.at_wait(1, "rm -f fwap0 card")
        self.assertEqual(self.watch("own 1\n")["now"], "own")

    def test_the_name_of_the_app_leads_to_its_own_wifi(self):
        def name(options):
            (self.root / "etc").mkdir(exist_ok=True)
            (self.root / "etc/firewalker.conf").write_text(f'OPTIONS="{options}"\n', encoding="utf8")
            subprocess.run([SHELL, SCRIPT.as_posix(), "name"], check=True, timeout=60,
                           env={**os.environ, "WIFI_ROOT": self.root.as_posix()})
            path = self.root / "etc/NetworkManager/dnsmasq-shared.d/firewalker.conf"
            return path.read_text(encoding="utf8") if path.exists() else None

        self.assertIsNone(name("--name pedal.example.com"), "it has no Wi-Fi of its own yet")
        own = self.root / "etc/NetworkManager/system-connections/firewalker-own.nmconnection"
        own.parent.mkdir(parents=True)
        own.touch()
        self.assertEqual(name("--no-passcode --name pedal.example.com"), "address=/pedal.example.com/10.73.71.1\n")
        self.assertIsNone(name("--no-passcode"))

    def test_without_a_network_it_starts_its_own(self):
        self.assertEqual(self.watch(waits=2)["now"], "none", "it is patient")
        self.assertEqual(self.watch(waits=6)["now"], "own")

    def test_it_goes_home_later_if_its_own_cannot_start(self):
        self.net("no-second-card")
        self.at_wait(5, "echo yes >home-is-near")
        self.assertEqual(self.watch(waits=12)["now"], "home")

    def test_a_joined_network_does_not_keep_it_from_home_if_its_own_cannot_start(self):
        self.net("no-second-card")
        self.net("wlan0", "joined\n")
        self.net("home-is-near")
        self.assertEqual(self.watch(waits=12)["now"], "home")

    def test_with_a_cable_it_does_not(self):
        self.net("cable")
        self.assertEqual(self.watch(waits=6)["now"], "none")

    def test_it_goes_home_when_that_is_back_and_nobody_is_on_its_own(self):
        self.on_its_own()
        self.net("home-is-near")
        self.net("phone")
        self.assertEqual(self.watch(waits=6)["now"], "own")
        (self.root / "net/phone").unlink()
        self.assertEqual(self.watch(waits=6)["now"], "home")

    def test_a_wish_for_its_own_is_carried_out_and_stays(self):
        self.net("wlan0", "home-1\n")
        self.net("home-is-near")
        self.assertEqual(self.watch("own 1\n", waits=9)["now"], "own")
        self.assertFalse(self.has("wlan0"))
        self.assertIn("ip address add 10.1.2.3/32 dev lo", self.has("log"), "phones still know that one")
        near = (self.root / "run/firewalker-wifi/networks").read_text(encoding="utf8").splitlines()
        self.assertEqual(near, ["90\topen\tOpen one", "60\tsae\tNew", "55\tother\tOffice", "40\tpsk\tCafe: big"])

    def test_a_wish_for_home_is_carried_out_or_its_own_comes_back(self):
        self.on_its_own()
        status = self.watch("home 1\n")
        self.assertEqual((status["now"], status["no_home"], status["busy"]), ("own", "yes", ""))
        self.net("home-is-near")
        status = self.watch("home 2\n")
        self.assertEqual((status["now"], status["no_home"]), ("home", ""))
        self.assertIn("ip -4 address flush dev lo label lo:home", self.has("log"))

    def test_it_joins_a_network_besides_its_own_and_leaves_it(self):
        self.on_its_own()
        self.net("joining", "Cafe: big\n")
        status = self.watch("join 1\nCafe: big\nright one\\\n")
        self.assertEqual((status["now"], status["joined"], status["address"]), ("own", "Cafe: big", "10.1.2.4"))
        self.assertFalse((self.root / "run/firewalker/wifi").exists(), "the password does not stay there")
        self.assertIn("tcp dport { 80, 443 } accept", self.has("door"))
        log = self.has("log")
        self.assertLess(log.index("nft -f"), log.index("up firewalker-joined"), "the door comes first")
        self.assertNotIn("right one", log, "others could see it in the list of programs")
        self.assertIn("802-11-wireless.channel 11", log, "there is one radio")
        self.assertNotIn("joined", self.watch("leave 2\n"))
        self.assertFalse((self.root / "run/NetworkManager/system-connections/firewalker-joined.nmconnection").exists())

    def test_ssh_works_again_when_it_came_home_by_itself(self):
        self.on_its_own()
        self.net("wlan0", "joined\n")
        self.at_wait(2, "echo home-1 >wlan0")
        self.at_wait(4, "rm -f fwap0 card")
        self.assertEqual(self.watch(waits=6)["now"], "home")
        self.assertIn("nft delete table inet firewalker", self.has("log"))

    def test_its_own_comes_back_while_it_has_joined_another(self):
        self.on_its_own()
        self.net("wlan0", "joined\n")
        self.net("joining", "Cafe\n")
        self.at_wait(2, "rm -f fwap0 card")
        status = self.watch(waits=5)
        self.assertEqual((status["now"], status["joined"]), ("own", "Cafe"))
        self.assertNotIn("nft delete", self.has("log"), "SSH stays closed there")

    def test_it_stays_on_both_when_it_is_started_again(self):
        self.on_its_own()
        self.net("wlan0", "joined\n")
        self.net("joining", "Cafe\n")
        self.net("home-is-near")
        status = self.watch(waits=6)
        self.assertEqual((status["now"], status["joined"]), ("own", "Cafe"))

    def test_the_app_cannot_stop_it_with_a_folder(self):
        self.net("wlan0", "home-1\n")
        wish = self.root / "run/firewalker/wifi"
        (wish / "inside").mkdir(parents=True)
        self.at_wait(2, 'mkdir -p "$WIFI_ROOT/run/firewalker/wifi/x" "$WIFI_ROOT/run/firewalker/wifi.taken/y"')
        self.at_wait(4, "printf 'own 1\\n' >\"$WIFI_ROOT/run/firewalker/wifi\"")
        self.assertEqual(self.watch(waits=8)["now"], "own")

    def test_the_name_of_a_network_adds_no_line(self):
        self.on_its_own()
        name = r"X\naddress=evil.example"
        near = self.root / "run/firewalker-wifi/networks"
        near.write_text(f"70\tpsk\t{name}\n", encoding="utf8", newline="\n")
        self.net("joining", f"{name}\n")
        status = self.watch(f"join 1\n{name}\nright one\\\n")
        self.assertEqual((status["joined"], status["address"]), (name, "10.1.2.4"))

    def test_a_wrong_password_leaves_it_on_its_own(self):
        self.on_its_own()
        status = self.watch("join 1\nCafe: big\nwrong one\n")
        self.assertEqual((status["now"], status["failed"]), ("own", "Cafe: big"))
        self.assertNotIn("joined", status)

    def test_the_address_from_home_is_there_unless_it_has_joined_another(self):
        self.net("wlan0", "home-1\n")
        self.net("joining", "Cafe: big\n")
        wish = '"$WIFI_ROOT/run/firewalker/wifi"'
        self.at_wait(5, f"printf 'join 1\\nCafe: big\\nwrong one\\n' >{wish}")
        self.at_wait(10, f"printf 'join 2\\nCafe: big\\nright one\\\\\\n' >{wish}")
        self.assertEqual(self.watch("own 1\n", waits=15)["joined"], "Cafe: big")
        log = [line for line in self.has("log").splitlines() if "dev lo " in line]
        self.assertEqual(sum(" add " in line for line in log), 2, "at first, and after the wrong password")
        self.assertIn(" flush ", log[-1])

    def test_a_wish_from_before_it_began_is_out_of_date(self):
        self.net("wlan0", "home-1\n")
        (self.root / "run/firewalker/wifi").write_text("own 1\n", encoding="utf8", newline="\n")
        self.assertEqual(self.watch(waits=3)["now"], "home")


if __name__ == "__main__":
    unittest.main()
