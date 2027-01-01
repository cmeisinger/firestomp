#!/bin/sh
# Installs what pack.sh made, twice, and checks that it works. It changes the computer it runs on,
# so it is for GitHub's, which are thrown away. There is no pedal there.
#
#     sh pi/try.sh 64    or 32, for the other package
set -eu
bits=$1
package=firewalker-pi-${bits}bit.tar.gz

fail() {
    echo "FAILED: $1" >&2
    sudo journalctl --unit firewalker --lines 40 --no-pager >&2
    sudo ss --listening --tcp --numeric --processes >&2
    exit 1
}
page() { curl --silent --fail --max-time 5 "http://127.0.0.1$1"; }
main_process() { systemctl show --property MainPID --value firewalker; }
# Until the page has these words in it. Between the page for Line 6's files and the app, it takes a moment.
shows() {
    tries=0
    until page / | grep -q "$1"; do
        tries=$((tries + 1))
        [ "$tries" -lt 20 ] || return 1
        sleep 1
    done
}
asks="One thing is missing"
app="<title>Firewalker</title>"
runs_as() { stat --format %U "/proc/$(main_process)"; }

if [ "${GITHUB_ACTIONS:-}" != true ]; then
    echo "This is only for GitHub's computers." >&2
    exit 1
fi
work=$(mktemp -d)
tar --extract --gzip --file "$package" --directory "$work"

# Everybody may have this file, so nothing of Line 6's is in it, and the licenses are.
if tar --list --gzip --file "$package" | grep "line6-data/\|icons_models/[A-Z]\|icons_models/icon-\|placeholder"; then
    fail "Line 6's files are in the package"
fi
for one in LICENSE NOTICE THIRD-PARTY-LICENSES; do
    [ -s "$work/firewalker/$one" ] || fail "$one is not in the package"
done

# Many people call their login on the Pi this.
sudo useradd --create-home firewalker

if sh "$work/firewalker/install.sh" 2>/dev/null; then fail "it installs without sudo"; fi
if sudo sh "$work/firewalker/install.sh" "http://a" 2>/dev/null; then fail "it takes an address for a name"; fi

# A program that lacks the right to run is not taken for one for another system.
chmod -x "$work/firewalker/firewalker"
if sudo sh "$work/firewalker/install.sh" 2>"$work/said"; then fail "it installs a program that may not run"; fi
grep -q "lacks the right to run" "$work/said" || fail "it does not say that the program may not run"
chmod +x "$work/firewalker/firewalker"

# Without Line 6's files it runs, and asks for them in the browser.
sudo sh "$work/firewalker/install.sh" pedal.example.com >"$work/said" || fail "it does not install without line6-data"
grep -q "the PC or Mac that has HX Edit" "$work/said" || fail "it does not say how to add line6-data"
shows "$asks" || fail "it does not ask for Line 6's files"
[ "$(systemctl show --property NRestarts --value firewalker)" = 0 ] || fail "it starts again and again"
[ "$(runs_as)" = firewalker-app ] || fail "the page for the files does not run as its own user"
curl --silent --fail --output /dev/null --header "Host: pedal.example.com" http://127.0.0.1/ \
    || fail "the page for the files does not answer to its public name"

# Somebody only looks around, until the next start.
curl --silent --fail --request POST http://127.0.0.1/line6/pretend || fail "it refuses the pretend pedal"
shows "$app" || fail "no pretend pedal from the page"
sudo systemctl restart firewalker
shows "$asks" || fail "it does not ask again after the pretend pedal"

# A browser copies the files. These are made up, in the same form. With `half` it goes away before the last one.
as_browser() {
    python3 - "$work/firewalker/sample-data" "$@" <<'PYTHON'
import json, pathlib, sys, urllib.request

top = pathlib.Path(sys.argv[1])
paths = [path for path in top.rglob("*") if path.is_file() and path.name not in ("PRACTICE-SET", "README.md")]

def post(where, body=b""):
    return urllib.request.urlopen(urllib.request.Request("http://127.0.0.1/line6" + where, body), timeout=20).read()

files = [{"name": path.relative_to(top).as_posix(), "size": path.stat().st_size} for path in paths]
number = json.loads(post("", json.dumps({"agreed": True, "files": files}).encode()))["id"]
for at, path in enumerate(paths[:-1] if "half" in sys.argv else paths):
    post(f"/{number}/{at}", path.read_bytes())
if "half" not in sys.argv:
    post(f"/{number}/done")
PYTHON
}
as_browser half || fail "it does not take Line 6's files"
sudo test -d /opt/firewalker/line6-data.partial || fail "nothing arrived, so half a copy proves nothing"
sudo systemctl restart firewalker
shows "$asks" || fail "half a copy looks whole"
sudo test ! -e /opt/firewalker/line6-data.partial || fail "half a copy stays"
as_browser || fail "it does not take all of Line 6's files"
shows "$app" || fail "the app does not begin when the files are there"
page /models | grep -q "Klon Centaur" || fail "no real names from the files that a browser sent"
[ "$(curl --silent --output /dev/null --write-out '%{http_code}' --request POST http://127.0.0.1/line6)" = 404 ] \
    || fail "it takes files although it has some"
sudo sh "$work/firewalker/install.sh" >/dev/null || fail "no update after files from a browser"
shows "$app" || fail "an update loses the files that a browser sent"
[ "$(sudo stat --format %U /opt/firewalker/line6-data/Helix.sym)" = root ] || fail "an update leaves them to the app"
# As the manual says it, for after an update of HX Edit.
sudo rm -r /opt/firewalker/line6-data
sudo systemctl restart firewalker
shows "$asks" || fail "it does not ask for new files"

sudo sed -i 's/^OPTIONS="/&--simulate /' /etc/firewalker.conf
sudo sh "$work/firewalker/install.sh"
page /build >/dev/null || fail "no pretend pedal without line6-data"
sudo sed -i 's/--simulate //' /etc/firewalker.conf

# Or copied beside install.sh, with scp.
cp -r "$work/firewalker/sample-data" "$work/firewalker/line6-data"
rm "$work/firewalker/line6-data/PRACTICE-SET"
sudo sh "$work/firewalker/install.sh"
# From here on, only what is on the Pi already counts.
rm -r "$work/firewalker/line6-data"
sudo touch /opt/firewalker/line6-data/mine

page /usage/day | grep -q '"with_helpers":true,"now":.*"samples":\[' || fail "it does not tell what it uses"
page /resources >"$work/said" || fail "it does not answer about the computer"
for one in '"cores":\[[0-9]' '"room":{"used":[1-9]' '"disk":{"in":' '"network":{"in":' '"up":[1-9]'; do
    grep -q "$one" "$work/said" || { cat "$work/said" >&2; fail "it does not tell all about the computer: $one"; }
done
# What it used before a restart. It is measured after one minute, and written when the app is stopped. There may be
# a file already, if the app ran that long before one of the restarts above. That would prove nothing.
kept=/opt/firewalker/usage.dat
# As the page expects them: how long ago, then five values.
samples='"samples":\[(\[[0-9]+(,[0-9.]+){4},([0-9.]+|null)\],?)+\]'
sudo systemctl stop firewalker
sudo rm -f "$kept"
sudo systemctl start firewalker
sleep 65
sudo test ! -e "$kept" || fail "it is written more often than it has to be"
sudo systemctl restart firewalker
[ "$(sudo head -c 8 "$kept")" = FWUSAGE1 ] || fail "what it used is not kept when it is stopped"
[ "$(sudo stat --format %U "$kept")" = firewalker-app ] || fail "what it used belongs to somebody else"
shows "$app" || fail "no app after a restart"
page /usage/day | grep -Eq "$samples" || fail "what it used before a restart is gone"
command -v arecord >/dev/null || fail "without what the tuner needs"
shows "$app" || fail "no app on port 80"
page /models | grep -q "Klon Centaur" || fail "no real names"
curl --silent --fail --output /dev/null --header "Host: firewalker.local" http://127.0.0.1/ \
    || fail "it does not answer to its .local name"
curl --silent --fail --output /dev/null --header "Host: pedal.example.com" http://127.0.0.1/ \
    || fail "it does not answer to its public name"
if curl --silent --fail --output /dev/null --header "Host: evil.example" http://127.0.0.1/; then
    fail "it answers to any name"
fi
[ "$(runs_as)" = firewalker-app ] || fail "it does not run as its own user"
grep -q "^Groups:.*\b$(getent group audio | cut -d : -f 3)\b" "/proc/$(main_process)/status" || fail "it may not hear the pedal"
if systemd-analyze verify /etc/systemd/system/firewalker.service 2>&1 | grep "firewalker.service"; then
    fail "systemd does not understand all of firewalker.service"
fi
systemctl is-enabled --quiet firewalker || fail "it would not start with the Pi"
sudo journalctl --unit firewalker --no-pager | grep -q "Using real names from /opt/firewalker" \
    || fail "it did not find its files"

# Somebody's own things have to survive an update.
echo '# mine' | sudo tee --append /etc/firewalker.conf >/dev/null
sudo sh -c 'mkdir -p /opt/firewalker/backups && echo kept >/opt/firewalker/backups/mine'
sudo sed -i 's/^OPTIONS=.*/OPTIONS="--view-only"/' /etc/firewalker.conf
# The first version ran as that login, and all it kept belonged to it.
sudo chown -R firewalker: /opt/firewalker
sudo sed -i 's/^User=.*/User=firewalker/' /etc/systemd/system/firewalker.service
sudo systemctl daemon-reload
sudo systemctl restart firewalker
# Until it has begun, its process still belongs to root.
tries=0
until page /build >/dev/null; do
    tries=$((tries + 1))
    [ "$tries" -lt 15 ] || fail "it did not start the old way"
    sleep 1
done
[ "$(runs_as)" = firewalker ] || fail "the old way was not set up, so the update proves nothing"
sudo sh "$work/firewalker/install.sh"
[ "$(runs_as)" = firewalker-app ] || fail "after an update it still runs as somebody's login"
[ "$(sudo stat --format %U /opt/firewalker/backups/mine)" = firewalker-app ] \
    || fail "the update did not hand over a backup"
[ "$(sudo stat --format %U /opt/firewalker/firewalker)" = root ] || fail "the app could replace its own program"
for one in photos/photos.json drawings/drawings.json; do
    [ "$(sudo stat --format %U "/opt/firewalker/$one")" = root ] || fail "the app could change its own files"
done
if sudo -u firewalker ls /opt/firewalker >/dev/null 2>&1; then fail "the login can look at what the app keeps"; fi
grep -q 'GROUP="firewalker-app"' /etc/udev/rules.d/70-firewalker.rules || fail "the app may not use the pedal"
grep -q '^# mine' /etc/firewalker.conf || fail "the update replaced the settings"
[ "$(sudo cat /opt/firewalker/backups/mine)" = kept ] || fail "the update lost a backup"
page /usage/day | grep -Eq "$samples" || fail "the update lost what the app used"
sudo test -e /opt/firewalker/line6-data/mine || fail "the update lost line6-data"
[ "$(sudo stat --format %U /opt/firewalker/line6-data/mine)" = root ] || fail "the app could change line6-data"
# A link in its place does not open what it leads to.
sudo install -d -m 700 "$work/secret"
sudo touch "$work/secret/HX_ModelCatalog.json"
sudo mv /opt/firewalker/line6-data "$work/aside"
sudo ln -s "$work/secret" /opt/firewalker/line6-data
sudo sh "$work/firewalker/install.sh" >/dev/null 2>&1 || true
[ "$(sudo stat --format %a "$work/secret")" = 700 ] || fail "an update opens what a link leads to"
sudo rm /opt/firewalker/line6-data
sudo mv "$work/aside" /opt/firewalker/line6-data
sudo sh "$work/firewalker/install.sh"
# From the network, as a phone. The computer it runs on never needs the passcode.
address=$(hostname -I | cut -d ' ' -f 1)
[ "$(curl --silent --output /dev/null --write-out '%{http_code}' "http://$address/models")" = 401 ] \
    || fail "without --no-passcode it lets everybody in"
[ "$(sudo stat --format '%a %U' /opt/firewalker/passcode.txt)" = "600 firewalker-app" ] \
    || fail "others can read the passcode"

# With HTTPS. The certificate is made up, because nobody can prove that they own this name.
name=pedal.example.com
sudo sed -i 's/^OPTIONS=.*/OPTIONS=""/' /etc/firewalker.conf
kept=/etc/letsencrypt/live/$name
sudo mkdir -p "$kept"
sudo openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 -subj "/CN=$name" \
    -keyout "$kept/privkey.pem" -out "$kept/fullchain.pem" 2>/dev/null
# GitHub's computers have a program of their own at 127.0.0.2:443, so nginx cannot have all of 443 there.
set_up() { sudo env HTTPS_AT="127.0.0.1:443 $address:443" sh "$work/firewalker/https.sh" "$name"; }
# Beside the folder that was unpacked, and not in it.
cp "$work/firewalker/https.sh" "$work/https.sh"
if echo n | sudo sh "$work/https.sh" "$name" >/dev/null 2>"$work/said"; then fail "HTTPS begins without the program"; fi
grep -q "not beside this script" "$work/said" || fail "it blames the name if the program is not there"
if echo n | sudo sh "$work/firewalker/https.sh" "$name" >/dev/null; then fail "HTTPS does not wait for a yes"; fi
echo y | set_up 2>"$work/said" || { cat "$work/said" >&2; fail "HTTPS was not set up"; }
grep -q "will not renew itself" "$work/said" || fail "it does not say that a certificate runs out"
secure() { curl --silent --insecure --max-time 5 --resolve "$name:443:$address" "$@"; }
secure --fail "https://$name/" | grep -q "<title>Firewalker</title>" || fail "no app with HTTPS"
[ "$(secure --output /dev/null --write-out '%{http_code}' "https://$name/models")" = 401 ] \
    || fail "with HTTPS everybody gets in without the passcode"
upgrade="Connection: Upgrade|Upgrade: websocket|Sec-WebSocket-Version: 13|Sec-WebSocket-Key: AAAAAAAAAAAAAAAAAAAAAA=="
live() {
    code=$1; shift
    old_ifs=$IFS; IFS="|"
    for line in $upgrade; do set -- "$@" --header "$line"; done
    IFS=$old_ifs
    # A connection that works stays open, until curl has waited long enough.
    [ "$(secure --http1.1 --output /dev/null --write-out '%{http_code}' "$@" "https://$name/live" || true)" = "$code" ]
}
key=$(secure --output /dev/null --write-out '%{http_code}' --cookie-jar "$work/cookies" \
    --header "Origin: https://$name" \
    --data "$(sudo cat /opt/firewalker/passcode.txt | head -1 | tr -d '\n')" "https://$name/passcode")
[ "$key" = 204 ] || fail "the passcode does not work with HTTPS, it says $key"
live 101 --cookie "$work/cookies" --header "Origin: https://$name" || fail "no live connection with HTTPS"
live 403 --cookie "$work/cookies" --header "Origin: https://evil.example" || fail "other sites get a live connection"
[ "$(curl --silent --output /dev/null --write-out '%{redirect_url}' --header "Host: $name" "http://$address/")" = \
    "https://$name/" ] || fail "the name does not lead to HTTPS"
[ "$(curl --silent --output /dev/null --write-out '%{http_code}' --header "Host: $name" --data 1 \
    "http://$address/offline-edits")" = 307 ] || fail "what is sent without HTTPS gets lost on the way"
curl --silent --fail --output /dev/null "http://$address/" || fail "the address does not work without HTTPS"
if curl --silent --max-time 3 --output /dev/null "http://$address:8088/"; then
    fail "the app can be reached past nginx"
fi
rights() { sudo sed -n 's/^CapEff:[[:space:]]*0*//p' "/proc/$(main_process)/status"; }
[ -z "$(rights)" ] || fail "with nginx in front the app still has more rights than others"
cp /etc/firewalker.conf "$work/before"
# As on a new Pi with the certificate and the key of an old one. The key is made up, and nothing uses it here.
[ ! -e /etc/systemd/system/certbot.service.d/firewalker.conf ] || fail "it renews with a key that is not there"
sudo touch /etc/letsencrypt/firewalker-aws
echo y | set_up >/dev/null || fail "HTTPS cannot be set up again"
[ ! -e /etc/NetworkManager ] || ! systemctl is-enabled --quiet NetworkManager-wait-online \
    || fail "the app waits for a network when the Pi starts"
grep -q "firewalker-aws" /etc/systemd/system/certbot.service.d/firewalker.conf \
    || fail "a copied certificate is not renewed"
sudo sh "$work/firewalker/install.sh" | grep -q "Open https://$name" || fail "an update does not know about HTTPS"
cmp /etc/firewalker.conf "$work/before" || fail "the options were changed again"
secure --fail --output /dev/null "https://$name/" || fail "no HTTPS after an update"
[ -z "$(rights)" ] || fail "an update gives the app more rights again"
# A second time that goes wrong, as nothing answers where the script looks.
if echo y | sudo env HTTPS_AT="127.0.0.5:443" sh "$work/firewalker/https.sh" "$name" >/dev/null 2>"$work/said"; then
    fail "HTTPS that does not answer is taken for good"
fi
grep -q "goes on without it" "$work/said" || { cat "$work/said" >&2; fail "HTTPS went wrong in another way"; }
sleep 3
curl --silent --fail --output /dev/null "http://$address/" || fail "nobody can reach the app after HTTPS went wrong"
echo y | set_up >/dev/null || fail "HTTPS cannot be set up after it went wrong"
secure --fail --output /dev/null "https://$name/" || fail "no HTTPS after it went wrong once"

# What sets up a new Pi is left out once it is done, and not before. Here a pretend one says so.
rehearse() {
    sudo rm -f /etc/cloud/cloud-init.disabled
    sudo mkdir -p /etc/cloud
    mkdir -p "$work/bin"
    printf '#!/bin/sh\necho "status: %s"\n' "$1" >"$work/bin/cloud-init"
    chmod +x "$work/bin/cloud-init"
    sudo env PATH="$work/bin:$PATH" sh "$work/firewalker/quick.sh" >/dev/null
    [ -e /etc/cloud/cloud-init.disabled ]
}
if rehearse running; then fail "it stops what still sets up the Pi"; fi
rehearse "done" || fail "what sets up a new Pi runs at every start"

# Updates that somebody asks for in the app. A pretend curl has GitHub's answers, so nothing is published for this.
# Not below /tmp or /var/tmp, as the app has its own of those.
releases=/srv/firewalker-releases
sudo install -d -o "$(id -u)" "$releases"
sudo tee /usr/local/bin/curl >/dev/null <<CURL
#!/bin/sh
number=
for last in "\$@"; do [ "\$last" != --write-out ] || number=yes; done
case \$last in
    https://api.github.com/*/releases/latest) file=$releases/latest ;;
    https://github.com/*) file=$releases/\${last##*/download/} ;;
    *) exec /usr/bin/curl "\$@" ;;
esac
code=200
cat "\$file" 2>/dev/null || code=404
[ -z "\$number" ] || printf %s "\$code"
[ "\$code" = 200 ] || exit 22
CURL
sudo chmod 755 "$releases" /usr/local/bin/curl
# Make a release of what is in a folder.
publish() {
    version=$1; commit=$2; folder=$3
    echo "$version $commit" >"$folder/VERSION"
    (cd "$folder" && rm -f SHA256SUMS && find . -type f ! -name SHA256SUMS -printf '%P\n' | LC_ALL=C sort \
        | tr '\n' '\0' | xargs -0 sha256sum >"$work/sums" && mv "$work/sums" SHA256SUMS)
    mkdir -p "$releases/v$version"
    tar --create --gzip --owner=0 --group=0 --file "$releases/v$version/$package" \
        --directory "$(dirname "$folder")" firewalker
    cp "$folder/SHA256SUMS" "$releases/v$version/SHA256SUMS-${bits}bit"
    sum=$(sha256sum "$releases/v$version/$package" | cut -d ' ' -f 1)
    cat >"$releases/latest" <<JSON
{"tag_name": "v$version", "draft": false, "prerelease": false, "immutable": true, "body": "- New",
 "assets": [{"name": "$package", "digest": "sha256:$sum"}]}
JSON
}
wish() { curl --silent --fail --header "Content-Type: application/json" --data "$1" http://127.0.0.1/update; }
# Wait until the app says this about its updates. It is away in between.
told() {
    tries=0
    until page /update | grep -q "$1"; do
        tries=$((tries + 1))
        [ "$tries" -lt 90 ] || { page /update || true; sudo journalctl --unit firewalker-update --no-pager; fail "$2"; }
        sleep 1
    done
}
commit=$(page /build)
mkdir "$work/good" "$work/bad"
cp -r "$work/firewalker" "$work/good/"
cp -r "$work/firewalker" "$work/bad/"

verify() { sudo python3 -I /usr/local/lib/firewalker/update.py verify; }
verify >"$work/said" || { cat "$work/said" >&2; fail "a new installation is not as it should be"; }
# One that the app does not need to start.
echo damaged | sudo tee --append /opt/firewalker/NOTICE >/dev/null
wish '{"to": "check"}' || fail "the app cannot ask for a check"
told '"changed":\["NOTICE"\]' "a damaged file is not found"

publish 9.0.0 "$commit" "$work/good/firewalker"
# The server remembers what it heard from the real GitHub, if that was reached.
sudo systemctl restart firewalker
told '"version":"9.0.0"' "a newer version is not announced"
wish '{"to": "install", "version": "9.0.0"}' || fail "the app cannot ask for an update"
told '"state":"done"' "the update was not installed"
grep -q "^9.0.0 " /usr/local/lib/firewalker/package/VERSION || fail "the new version is not there"
verify >/dev/null || fail "the update did not repair the damaged file"
sudo test -e /opt/firewalker/line6-data/mine || fail "an update from the app lost line6-data"

# One that says it is fine and then does not run. The one before comes back.
printf '#!/bin/sh\n[ "$1" = --help ] || [ "$3" = --help ]\n' >"$work/bad/firewalker/firewalker"
publish 9.0.1 0000000 "$work/bad/firewalker"
sudo rm /run/firewalker-update/last
sudo systemctl restart firewalker
told '"version":"9.0.1"' "the next version is not announced"
# So long after one update the app takes no wish for another.
sleep 11
wish '{"to": "install", "version": "9.0.1"}' || fail "the app cannot ask for the next update"
told '"state":"back"' "a version that does not run stays"
grep -q "^9.0.0 " /usr/local/lib/firewalker/package/VERSION || fail "the version before is not back"
verify >/dev/null || fail "after going back not all is as it was"

# Whoever has taken over the app can leave anything there. It is gone soon, and does no harm.
for made in "ln -s /etc/shadow" "mkfifo" "mkdir"; do
    # shellcheck disable=SC2086 # a program and its options
    sudo -u firewalker-app $made /run/firewalker/update
    tries=0
    while sudo test -e /run/firewalker/update || sudo test -L /run/firewalker/update; do
        tries=$((tries + 1))
        [ "$tries" -lt 20 ] || fail "$made stays as a wish"
        sleep 1
    done
done
systemctl is-active --quiet firewalker-update.path || fail "it no longer waits for a wish"

# A package that is not whole changes nothing.
cp -r "$work/good/firewalker" "$work/damaged"
echo damaged >>"$work/damaged/wifi.sh"
if sudo sh "$work/damaged/install.sh" >/dev/null 2>&1; then fail "it installs a damaged package"; fi
page /build >/dev/null || fail "a damaged package stops the app"
verify >/dev/null || fail "a damaged package changes something"
sudo test ! -e /usr/local/lib/firewalker/package.new || fail "a damaged package stays on the card"

# By hand, one that does not run is not put back at the next start, whatever was installed after it.
if sudo sh "$work/bad/firewalker/install.sh" >/dev/null 2>&1; then fail "it says that a broken version runs"; fi
sudo test ! -e /usr/local/lib/firewalker/unfinished || fail "a broken version comes back at the next start"
# Unpacked over an older package, which had one more file.
echo old >"$work/good/firewalker/photos/old one.jpg"
sudo sh "$work/good/firewalker/install.sh" >/dev/null || fail "it does not go back by hand"
page /build >/dev/null || fail "it does not run after going back by hand"
verify >/dev/null || fail "a file of an older package is installed"

# Switched off in the middle.
sudo touch /usr/local/lib/firewalker/unfinished
sudo rm /opt/firewalker/real-names.json
sudo systemctl start firewalker-update
sudo test -e /opt/firewalker/real-names.json || fail "an update that was cut off is not finished"
if sudo -u firewalker-app touch /usr/local/lib/firewalker/x 2>/dev/null; then fail "the app can change root's copy"; fi
if systemd-analyze verify /etc/systemd/system/firewalker-update.path 2>&1 | grep "firewalker-update"; then
    fail "systemd does not understand all of firewalker-update"
fi
sudo rm /usr/local/bin/curl

# It comes back by itself, and stops when told.
before=$(main_process)
sudo kill -9 "$before"
sleep 8
page /build >/dev/null || fail "it did not come back after a crash"
[ "$(main_process)" != "$before" ] || fail "it was never stopped"
sudo systemctl stop firewalker
sudo journalctl --unit firewalker --lines 5 --no-pager | grep -q "Stopped" || fail "it did not stop properly"
echo "All fine"
