#!/bin/sh
# Puts what a Raspberry Pi needs into one file: firewalker-pi-64bit.tar.gz or firewalker-pi-32bit.tar.gz. GitHub makes
# both for every change. The program says which Raspberry Pi OS it is for, and the name of the file tells people.
# Line 6's files are left out, even if they are here: nobody may pass them on. install.sh says how to add your own.
#
#     sh pi/pack.sh <the program, built for the Pi>
set -eu

program=$1
top=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# So that the name is true: 64-bit (02) for ARM's 64-bit processors (b7), or 32-bit (01) for ARM's others (28).
case $(od -An -t x1 -j 4 -N 1 "$program")$(od -An -t x1 -j 18 -N 1 "$program") in
    " 02 b7") bits=64 ;;
    " 01 28") bits=32 ;;
    *)
        echo "$program is not for a Raspberry Pi." >&2
        exit 1
        ;;
esac

mkdir "$work/firewalker"
install -m 755 "$program" "$work/firewalker/firewalker"
cd "$top"
cp -r sample-data photos drawings real-names.json option-notes.json gear-notes.json \
    LICENSE NOTICE THIRD-PARTY-LICENSES \
    pi/install.sh pi/https.sh pi/ports.sh pi/quick.sh pi/firewalker.service \
    pi/wifi.sh pi/firewalker-wifi.service pi/70-firewalker.rules \
    pi/update.py pi/firewalker-update.service pi/firewalker-update.path "$work/firewalker/"
sh tools/checksums.sh "$work/firewalker"
# It is published beside the package, so that an installation can be compared with it later.
cp "$work/firewalker/SHA256SUMS" "SHA256SUMS-${bits}bit"
tar --create --gzip --owner=0 --group=0 --file "firewalker-pi-${bits}bit.tar.gz" --directory "$work" firewalker
