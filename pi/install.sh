#!/bin/sh
# Installs Firewalker on a Raspberry Pi, or updates it. Run it on the Pi, from the unpacked folder:
#
#     sudo sh firewalker/install.sh [a public name for it, such as pedal.example.com]
#
# The name only counts the first time. After that it is in /etc/firewalker.conf.
# Backups, favorites, the passcode, S3 keys, line6-data and /etc/firewalker.conf stay as they are.
# If there is a line6-data folder beside this file, it goes to the app, in place of an earlier one. So does my-gear, with
# names, notes and photos of your own.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
home=/opt/firewalker
# Root's own folder. The app cannot write there.
keep=/usr/local/lib/firewalker
name=${1:-}
# Not `firewalker`: people call their own login that, and it must not run the app.
user=firewalker-app

if [ "$(id -u)" -ne 0 ]; then
    echo "Run it with sudo: sudo sh $0" >&2
    exit 1
fi
if [ ! -f "$here/firewalker" ] || [ ! -x "$here/firewalker" ]; then
    echo "The program firewalker is not beside this script, or lacks the right to run, as after unpacking on Windows." >&2
    echo "Unpack the package on the Pi with tar, and run install.sh from there. Nothing was changed." >&2
    exit 1
fi
if ! "$here/firewalker" --help >/dev/null 2>&1; then
    # The fifth byte of a program says which kind it is.
    bits=64
    [ "$(od -An -t x1 -j 4 -N 1 "$here/firewalker")" != " 01" ] || bits=32
    echo "This package is for the $bits-bit Raspberry Pi OS, and does not run on this system. Nothing was changed." >&2
    echo "There is a 64-bit and a 32-bit package. To see which one you need, type: getconf LONG_BIT" >&2
    exit 1
fi

if [ -n "$name" ] && ! "$here/firewalker" --name "$name" --help >/dev/null 2>&1; then
    echo "$name is not a name such as pedal.example.com. Nothing was changed." >&2
    exit 1
fi

# One at a time. update.py has the lock already when it runs this.
if [ -z "${FIREWALKER_HAS_LOCK:-}" ]; then
    exec 9>/run/firewalker-install.lock
    if ! flock --nonblock 9; then
        echo "An update is under way. Try again in some minutes. Nothing was changed." >&2
        exit 1
    fi
fi

# This comes before the app is stopped, as it can take minutes. The first is for the tuner and the tracks, the others
# are for a Wi-Fi of its own. The app works without them.
missing=
for one in arecord:alsa-utils python3:python3 iw:iw dnsmasq:dnsmasq-base nft:nftables; do
    command -v "${one%:*}" >/dev/null || missing="$missing ${one#*:}"
done
if [ -n "$missing" ]; then
    echo "Getting$missing first. That can take some minutes."
    # shellcheck disable=SC2086 # one word for each
    { apt-get update --quiet && DEBIAN_FRONTEND=noninteractive apt-get install --quiet --yes $missing; } >/dev/null \
        || echo "The tuner or a Wi-Fi of its own may not work yet. With internet: sudo apt install$missing" >&2
fi

# It gets a user of its own, which can do nothing else.
if ! id "$user" >/dev/null 2>&1; then
    useradd --system --user-group --no-create-home --home-dir "$home" --shell /usr/sbin/nologin "$user"
fi

# Root keeps a whole copy of the package, and of the one before. If the Pi is switched off in the middle of all that
# follows, firewalker-update.service does it again from there. A new version that does not run goes back to the other.
install -d "$keep"
new=$here
if [ "$here" != "$keep/package" ]; then
    rm -rf "$keep/package.new"
    mkdir "$keep/package.new"
    # Only what the list names. Line 6's files, one's own, and what an older package left there are no part of a
    # version. All this comes before anything is touched: the card can be full, or the package damaged.
    if ! (cd "$here" && cut -c 67- SHA256SUMS | xargs -d '\n' cp --parents -t "$keep/package.new" SHA256SUMS) \
        || ! (cd "$keep/package.new" && sha256sum --check --quiet SHA256SUMS); then
        rm -rf "$keep/package.new"
        echo "The package is not whole, or did not fit on the card. Nothing was changed." >&2
        exit 1
    fi
    chown -R root: "$keep/package.new"
    chmod -R u=rwX,go=rX "$keep/package.new"
    sync
    touch "$keep/unfinished"
    if [ -e "$keep/package" ] && ! cmp -s "$here/VERSION" "$keep/package/VERSION"; then
        rm -rf "$keep/previous"
        mv "$keep/package" "$keep/previous"
    fi
    rm -rf "$keep/package"
    mv "$keep/package.new" "$keep/package"
    # From here on this one counts: `here` can be the previous package, which has just made room.
    new=$keep/package
fi
touch "$keep/unfinished"
sync

if [ -e /etc/systemd/system/firewalker.service ]; then
    systemctl stop firewalker
fi
install -d -o "$user" -g "$user" -m 750 "$home"
# What is there may be from when the app ran as `firewalker`, or was copied from another computer.
# The program and its own files are put there again below, and belong to root.
chown -R "$user:" "$home"
install -T -m 755 "$new/firewalker" "$home/firewalker"
for part in sample-data photos drawings real-names.json option-notes.json gear-notes.json \
    LICENSE NOTICE THIRD-PARTY-LICENSES; do
    rm -rf "${home:?}/$part"
    cp -r "$new/$part" "$home/$part"
    chmod -R u=rwX,go=rX "$home/$part"
done
# Line 6's files, which everybody copies from their own HX Edit. They are not in the package. Without them the app asks
# for them in the browser, and puts them there itself. Until the next update they are its own then, as it runs without
# the rights to give them to root. That is no more than it can do anyway: the folder that they are in is its own, too.
if [ -e "$here/line6-data/HX_ModelCatalog.json" ]; then
    rm -rf "$home/line6-data"
    cp -r "$here/line6-data" "$home/line6-data"
fi
if [ -d "$here/my-gear" ]; then
    rm -rf "$home/my-gear"
    cp -r "$here/my-gear" "$home/my-gear"
fi
# What a copy in the browser left behind.
rm -rf "$home/line6-data.partial" "$home/line6-data.old"
# Everybody who opens the app can see what is in them, so nothing there may lead to a file elsewhere.
for part in line6-data my-gear; do
    if [ -d "$here/$part" ] && [ -d "$home/$part" ] && [ ! -L "$home/$part" ]; then
        find "$home/$part" ! -type f ! -type d -delete
    fi
done
# The app may write beside them. So a link there is left alone, as it could lead to files of root's.
for part in line6-data my-gear; do
    if [ -d "$home/$part" ] && [ ! -L "$home/$part" ]; then
        chown -R root: "$home/$part"
        chmod -R u=rwX,go=rX "$home/$part"
    fi
done

if [ ! -e /etc/firewalker.conf ]; then
    cat >/etc/firewalker.conf <<CONF
# How Firewalker runs. After a change: sudo systemctl restart firewalker
#
# --no-passcode  Every device on the network gets in. Without it, phones have to give a passcode
#                once. To see it: sudo cat /opt/firewalker/passcode.txt
# --name NAME    A public name that leads to this Pi, such as pedal.example.com.
# --view-only    Look at the pedal, but refuse to change it.
OPTIONS="--no-passcode${name:+ --name $name}"
CONF
fi

install -m 644 "$new/70-firewalker.rules" /etc/udev/rules.d/70-firewalker.rules
udevadm control --reload
# For a pedal that is plugged in already.
udevadm trigger --subsystem-match=usb --attr-match=idVendor=0e41
for unit in firewalker.service firewalker-wifi.service firewalker-update.service firewalker-update.path; do
    install -m 644 "$new/$unit" "/etc/systemd/system/$unit"
done
# Root runs these, so they are not where the app can write.
install -m 755 "$new/wifi.sh" "$keep/wifi.sh"
install -m 644 "$new/update.py" "$keep/update.py"
sh "$new/ports.sh"
sync
systemctl enable --quiet firewalker-update.service
systemctl enable --quiet --now firewalker-update.path
sh /usr/local/lib/firewalker/wifi.sh name
if systemctl is-enabled --quiet firewalker-wifi; then systemctl restart firewalker-wifi; fi
systemctl enable --quiet firewalker
systemctl start firewalker

# It may take a moment, and a port that is taken shows only then.
tries=0
until curl --silent --fail --max-time 2 --output /dev/null http://127.0.0.1/build; do
    tries=$((tries + 1))
    if [ "$tries" -ge 15 ]; then
        echo "It was installed, but does not answer. What it says:" >&2
        journalctl --unit firewalker --lines 20 --no-pager >&2
        # By hand, somebody sees this and may install another version. The next start must not put this one back.
        [ -n "${FIREWALKER_HAS_LOCK:-}" ] || rm -f "$keep/unfinished"
        exit 1
    fi
    sleep 1
done
rm "$keep/unfinished"
echo "Firewalker is running, build $(curl --silent http://127.0.0.1/build)."
# Not `name`: on an update, what was chosen before counts.
known=$(sed -n 's/^OPTIONS=.*--name \([^ "]*\).*/\1/p' /etc/firewalker.conf)
scheme=http
# Only if https.sh came to its end, the app is behind nginx.
if [ -n "$known" ] && grep -q '^OPTIONS=.*--listen 127\.0\.0\.1:8088' /etc/firewalker.conf; then scheme=https; fi
address=$scheme://${known:-$(hostname).local}
if [ -e "$home/line6-data/HX_ModelCatalog.json" ] || grep -q '^OPTIONS=.*--simulate' /etc/firewalker.conf; then
    echo "Open $address on a phone in the same network."
else
    echo "One thing is missing: some files of Line 6's, which cannot be in this package. Open $address"
    echo "on the PC or Mac that has HX Edit. The page there copies them, and then the app begins."
fi

sh "$new/quick.sh" || echo "The Pi will not start sooner, but everything else works." >&2

# What this one leaves out, as it needs an answer from somebody.
if [ "$scheme" = http ]; then
    echo "Not set up: HTTPS, for a name of your own: sudo sh $new/https.sh ${known:-pedal.example.com}"
fi
if [ ! -e /etc/NetworkManager/system-connections/firewalker-own.nmconnection ]; then
    echo "Not set up: a Wi-Fi of its own, for playing elsewhere: sudo sh $new/wifi.sh setup"
fi
