#!/bin/sh
# Lets the Pi start sooner, by leaving out what Firewalker does not need. install.sh and https.sh run this.
# What it changes counts from the next start. docs/raspberry-pi.md says how to undo it.
set -eu

# nginx waits until there is a network, which takes a minute where there is none. It does not have to, as it answers
# on every address, also on those that come later.
if [ -e /etc/nginx/conf.d/firewalker.conf ] && systemctl is-enabled --quiet NetworkManager-wait-online 2>/dev/null; then
    systemctl disable --quiet NetworkManager-wait-online
    echo "From the next start, the app does not wait for a network."
fi
# This sets up a new Pi the first time it is switched on. Before it is done with that, it has to stay.
if [ -d /etc/cloud ] && [ ! -e /etc/cloud/cloud-init.disabled ] &&
    cloud-init status 2>/dev/null | grep -q '^status: done$'; then
    touch /etc/cloud/cloud-init.disabled
    echo "From the next start, what sets up a new Pi (cloud-init) is left out."
fi
