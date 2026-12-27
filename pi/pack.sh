#!/bin/sh
# Puts what a Raspberry Pi needs into one file, firewalker-pi.tar.gz. GitHub does this for every change.
# Line 6's files are left out, even if they are here: nobody may pass them on. install.sh says how to add your own.
#
#     sh pi/pack.sh <the program, built for the Pi>
set -eu

program=$1
top=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir "$work/firewalker"
install -m 755 "$program" "$work/firewalker/firewalker"
cd "$top"
cp -r sample-data photos real-names.json option-notes.json gear-notes.json LICENSE NOTICE THIRD-PARTY-LICENSES \
    pi/install.sh pi/https.sh pi/ports.sh pi/quick.sh pi/firewalker.service \
    pi/wifi.sh pi/firewalker-wifi.service pi/70-firewalker.rules \
    pi/update.py pi/firewalker-update.service pi/firewalker-update.path "$work/firewalker/"
sh tools/checksums.sh "$work/firewalker"
# It is published beside the package, so that an installation can be compared with it later.
cp "$work/firewalker/SHA256SUMS" SHA256SUMS
tar --create --gzip --owner=0 --group=0 --file firewalker-pi.tar.gz --directory "$work" firewalker
