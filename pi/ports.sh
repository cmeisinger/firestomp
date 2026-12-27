#!/bin/sh
# Lets the app use ports below 1024 only while it needs one. With nginx in front it does not.
# install.sh and https.sh run this.
set -eu

limits=/etc/systemd/system/firewalker.service.d
if grep -q '^OPTIONS=.*--listen 127\.0\.0\.1:8088' /etc/firewalker.conf; then
    install -d "$limits"
    cat >"$limits/ports.conf" <<'CONF'
# Made by Firewalker's ports.sh. nginx has the low ports, so the app needs no permission for them.
[Service]
AmbientCapabilities=
CapabilityBoundingSet=
CONF
else
    rm -f "$limits/ports.conf"
fi
systemctl daemon-reload
