#!/bin/sh
# Adds HTTPS to Firewalker on a Raspberry Pi, with a certificate that renews itself. Run it on the Pi:
#
#     sudo sh firewalker/https.sh pedal.example.com
#
# The name has to be in Amazon Route 53. Let's Encrypt cannot reach a Pi at home, so it looks for proof
# in the name's DNS, which the Pi puts there with an AWS key. docs/raspberry-pi.md says which rights that key needs.
#
# nginx then answers phones, and the app only answers nginx. The Pi's address and its .local name go on
# working without HTTPS, as they are also there without the internet.
set -eu

name=${1:-}
here=$(cd "$(dirname "$0")" && pwd)
home=/opt/firewalker
conf=/etc/firewalker.conf
keys=/etc/letsencrypt/firewalker-aws
site=/etc/nginx/conf.d/firewalker.conf
kept=/etc/letsencrypt/live/$name
inside=127.0.0.1:8088
# Every address of the Pi. try.sh asks for less.
at=${HTTPS_AT:-443}

if [ "$(id -u)" -ne 0 ]; then
    echo "Run it with sudo: sudo sh $0 $name" >&2
    exit 1
fi
if [ ! -x "$home/firewalker" ] || [ ! -e "$conf" ]; then
    echo "Install Firewalker first, with install.sh. Nothing was changed." >&2
    exit 1
fi
# The one beside this script. The app could put another in its own folder, and this runs as root.
if [ ! -f "$here/firewalker" ] || [ ! -x "$here/firewalker" ]; then
    echo "The program firewalker is not beside this script, or lacks the right to run." >&2
    echo "Unpack the package on the Pi with tar, and run https.sh from there. Nothing was changed." >&2
    exit 1
fi
if [ -z "$name" ] || ! "$here/firewalker" --name "$name" --help >/dev/null 2>&1; then
    echo "Say which name it is for, such as pedal.example.com. Nothing was changed." >&2
    exit 1
fi

echo "The app is started again on the way. Changes to a preset that are not saved are lost."
printf "Go on? [y/N] "
read -r answer
[ "$answer" = y ] || { echo "Nothing was changed."; exit 1; }

apt-get update --quiet
DEBIAN_FRONTEND=noninteractive apt-get install --quiet --yes nginx certbot python3-certbot-dns-route53

if [ ! -e "$kept/fullchain.pem" ]; then
    if [ ! -e "$keys" ]; then
        echo "The AWS key that may prove that $name is yours. It stays on this Pi, where only root can read it."
        printf "Access key ID: "
        read -r id
        printf "Secret access key (not shown): "
        # It comes back whatever happens.
        trap 'stty echo 2>/dev/null || true' EXIT
        stty -echo 2>/dev/null || true
        read -r secret
        stty echo 2>/dev/null || true
        echo
        install -d -m 700 /etc/letsencrypt
        (umask 077 && printf '[default]\naws_access_key_id = %s\naws_secret_access_key = %s\n' "$id" "$secret" >"$keys")
    fi
    export AWS_SHARED_CREDENTIALS_FILE="$keys"
    if ! certbot certonly --dns-route53 --domain "$name" --deploy-hook "systemctl try-reload-or-restart nginx"; then
        rm -f "$keys"
        echo "There is no certificate, so the app was left as it was. Run this again to type another key." >&2
        exit 1
    fi
    # A rehearsal, so that it does not go wrong for the first time in two months.
    certbot renew --cert-name "$name" --dry-run --no-random-sleep-on-renew \
        || echo "The certificate is there, but renewing it did not work. Look at that before it runs out." >&2
fi
# What renews it runs twice a day, came with certbot, and needs the key too. Also if the certificate and the key were
# copied from another Pi.
if [ -e "$keys" ]; then
    install -d /etc/systemd/system/certbot.service.d
    printf '[Service]\nEnvironment=AWS_SHARED_CREDENTIALS_FILE=%s\n' "$keys" \
        >/etc/systemd/system/certbot.service.d/firewalker.conf
    systemctl daemon-reload
    systemctl enable --quiet --now certbot.timer
else
    echo "There is a certificate, but no AWS key in $keys, so it will not renew itself." >&2
    echo "Copy that file from the other Pi, and run this again." >&2
fi

listen=$(for one in $at; do echo "    listen $one ssl http2;"; done)
cat >"$site" <<CONF
# Made by Firewalker's https.sh, which writes it anew each time.
map \$http_upgrade \$firewalker_connection {
    default upgrade;
    "" "";
}
limit_conn_zone \$binary_remote_addr zone=firewalker_phones:1m;

# The Pi's address and its .local name. They work without the internet too.
server {
    listen 80 default_server;
    include /etc/nginx/firewalker-app.conf;
}
server {
    listen 80;
    server_name $name;
    # With 301 or 302, what somebody sends would become a mere question, and get lost.
    return 307 https://$name\$request_uri;
}
server {
$listen
    server_name $name;
    ssl_certificate $kept/fullchain.pem;
    ssl_certificate_key $kept/privkey.pem;
    ssl_session_cache shared:firewalker:1m;
    include /etc/nginx/firewalker-app.conf;
}
CONF
cat >/etc/nginx/firewalker-app.conf <<CONF
# Made by Firewalker's https.sh. The app looks at Host, and at who asks, as if there were no nginx.
location / {
    proxy_pass http://$inside;
    proxy_http_version 1.1;
    proxy_set_header Host \$http_host;
    proxy_set_header X-Real-IP \$remote_addr;
    proxy_set_header Upgrade \$http_upgrade;
    proxy_set_header Connection \$firewalker_connection;
    proxy_buffering off;
    proxy_read_timeout 5m;
    client_max_body_size 5m;
    limit_conn firewalker_phones 60;
}
CONF
# Debian's own page would want port 80 as well.
rm -f /etc/nginx/sites-enabled/default
nginx -t

# The last `--listen` counts, and an update leaves this file alone.
before=$(mktemp)
cp -p "$conf" "$before"
grep -q "^OPTIONS=.*--listen $inside" "$conf" || sed -i "s/^OPTIONS=\"\(.*\)\"/OPTIONS=\"\1 --listen $inside\"/" "$conf"
grep -q "^OPTIONS=.*--name " "$conf" || sed -i "s/^OPTIONS=\"\(.*\)\"/OPTIONS=\"\1 --name $name\"/" "$conf"
sh "$here/ports.sh"
sh "$here/wifi.sh" name
systemctl restart firewalker
systemctl enable --quiet nginx
why() { journalctl --unit nginx --lines 15 --no-pager >&2; }
systemctl restart nginx || why

tries=0
until curl --silent --fail --max-time 2 --output /dev/null --insecure \
    --resolve "$name:443:127.0.0.1" "https://$name/build"; do
    tries=$((tries + 1))
    if [ "$tries" -ge 15 ]; then
        why
        systemctl disable --quiet --now nginx || true
        cp -p "$before" "$conf"
        # If there was HTTPS before, the app would still wait for nginx, and nobody could reach it.
        sed -i "/^OPTIONS=/s/ *--listen $inside//" "$conf"
        sh "$here/ports.sh"
        systemctl restart firewalker
        echo "It did not answer with HTTPS, so the app goes on without it." >&2
        exit 1
    fi
    sleep 1
    # It may only have been too early, such as before the app let go of the port.
    systemctl is-active --quiet nginx || systemctl restart nginx || true
done
rm -f "$before"
sh "$here/quick.sh" || echo "The Pi will not start sooner, but everything else works." >&2
echo "Open https://$name on a phone in the same network. The app keeps its colors and other choices for each"
echo "address, so choose them once more there, and add that address to the Home Screen."
