#!/bin/sh
# Gives the Pi a Wi-Fi of its own, for where there is no other. It starts by itself if the Pi finds no network that
# it knows, and from the app: Settings, then Wi-Fi.
#
#     sudo sh firewalker/wifi.sh setup      asks for a name and a password, once
#
# While it is on, the Pi can also join a network that is near, for the internet. The app
# can be opened from there too, but nothing else on the Pi.
#
# firewalker-wifi.service runs `watch`. The app may not change the network: it leaves a wish, and this carries it out.
set -eu

own=firewalker-own
joined=firewalker-joined
# The one radio of the Pi does both. Its own Wi-Fi gets a card that exists only while it is on.
card=wlan0
own_card=fwap0
# One that other networks hardly use.
own_address=10.73.71.1
# Only the tests set what begins with WIFI_.
root=${WIFI_ROOT:-}
file=$root/etc/NetworkManager/system-connections/$own.nmconnection
names=$root/etc/NetworkManager/dnsmasq-shared.d/firewalker.conf
status=$root/run/firewalker-wifi/status
near=$root/run/firewalker-wifi/networks
wish=$root/run/firewalker/wifi
# Only until the Pi is switched off, as a password is in it.
joined_file=$root/run/NetworkManager/system-connections/$joined.nmconnection

# How long the Pi may be without any network before it starts its own, and how often it then looks
# whether the other one is back, while nobody uses its own. In seconds.
patience=${WIFI_PATIENCE:-60}
look_again=${WIFI_LOOK_AGAIN:-300}

setup() {
    for program in nmcli iw nft dnsmasq; do
        command -v "$program" >/dev/null || { echo "This needs $program, as Raspberry Pi OS has it." >&2; exit 1; }
    done
    printf "Name of the Pi's own Wi-Fi [Firewalker]: "
    read -r name
    name=${name:-Firewalker}
    case $name in
        *[!A-Za-z0-9._\ -]* | " "* | *" ") echo "Use only letters, numbers, spaces, dots and dashes." >&2; exit 1 ;;
    esac
    [ "${#name}" -le 32 ] || { echo "That is too long. 32 letters at most." >&2; exit 1; }
    if [ -t 0 ]; then trap 'stty echo' EXIT; stty -echo; fi
    printf "Password for it, 8 letters or more. It does not show: "
    read -r password
    printf "\nOnce more: "
    read -r again
    printf "\n"
    [ "$password" = "$again" ] || { echo "Those were not the same. Nothing was changed." >&2; exit 1; }
    case $password in
        *[!!-~]* | *\\*) echo "Use only letters, numbers and signs, without spaces, accents or \\." >&2; exit 1 ;;
    esac
    if [ "${#password}" -lt 8 ] || [ "${#password}" -gt 63 ]; then
        echo "It has to have 8 to 63 letters. Nothing was changed." >&2
        exit 1
    fi
    # Without pmf=1, NetworkManager offers WPA3 as well, which the radio of a Pi cannot do for its own network. Phones
    # then say that the password is wrong.
    (
        umask 077
        cat >"$file" <<CONF
[connection]
id=$own
uuid=$(cat /proc/sys/kernel/random/uuid)
type=wifi
interface-name=$own_card
autoconnect=false

[wifi]
mode=ap
band=bg
ssid=$name

[wifi-security]
key-mgmt=wpa-psk
proto=rsn
pairwise=ccmp
group=ccmp
pmf=1
psk=$password

[ipv4]
method=shared
address1=$own_address/24

[ipv6]
method=disabled
CONF
    )
    lead_name
    nmcli connection load "$file"
    systemctl enable --quiet firewalker-wifi
    systemctl restart firewalker-wifi
    echo "The Pi has its own Wi-Fi now, called $name. It is off until it is needed."
}

# Have the app's public name lead to the Pi on its own Wi-Fi too. install.sh and https.sh do this again, as the
# name may be newer than the Wi-Fi. It counts from when its own Wi-Fi starts next.
lead_name() {
    [ -e "$file" ] || return 0
    public=$(sed -n 's/^OPTIONS=.*--name \([^ "]*\).*/\1/p' "$root/etc/firewalker.conf")
    mkdir -p "$(dirname "$names")"
    if [ -n "$public" ]; then echo "address=/$public/$own_address" >"$names"; else rm -f "$names"; fi
}

is_up() { nmcli --get-values GENERAL.STATE device show "$1" 2>/dev/null | grep -q '^100'; }

# Whether the Pi is on a network that it joined besides its own.
is_joined() {
    is_up "$card" && [ "$(nmcli --get-values GENERAL.CONNECTION device show "$card" 2>/dev/null)" = "$joined" ]
}

# Which Wi-Fi the Pi has: own, home or none. A network that it only joined is not home.
network() {
    if is_up "$own_card"; then echo own; elif is_up "$card" && ! is_joined; then echo home; else echo none; fi
}

has_cable() { nmcli --terse --fields TYPE,STATE device | grep -q '^ethernet:connected$'; }

# The Wi-Fi networks that the Pi knows, without those of this program.
homes() {
    nmcli --terse --escape no --fields UUID,TYPE,NAME connection show |
        sed -n "/:802-11-wireless:firewalker-/d; s/:802-11-wireless:.*//p"
}

ssid() { nmcli --escape no --get-values 802-11-wireless.ssid connection show "$1" 2>/dev/null | head -n 1; }

# The Pi's address on the network that is not its own.
address() { ip -4 -o address show dev "$card" scope global | sed -n 's/.* inet \([0-9.]*\)\/.*/\1/p' | head -1; }

# Tell the app how things are. Not with `echo`: a stranger's network can have a name that it would make two lines of.
tell() {
    home=
    if [ "$1" = home ]; then
        home=$(nmcli --escape no --get-values GENERAL.CON-UUID device show "$card" 2>/dev/null || true)
    fi
    home=${home:-$(homes | head -1)}
    {
        printf 'now=%s\n' "$1"
        if [ -n "$home" ]; then printf 'home=%s\n' "$(ssid "$home")"; fi
        printf 'own=%s\n' "$(ssid "$own")"
        printf 'no_home=%s\nbusy=%s\n' "$no_home" "$busy"
        if [ "$1" = own ] && is_joined; then
            printf 'joined=%s\n' "$(ssid "$joined")"
            printf 'address=%s\n' "$(address)"
        fi
        printf 'failed=%s\n' "$failed"
    } >"$status.new"
    mv "$status.new" "$status"
}

# Write down which networks are near: signal, lock and name. If it cannot look, the last list stays.
look() {
    name=$(ssid "$own")
    nmcli --terse --escape no --fields SIGNAL,SECURITY,SSID device wifi list ifname "$card" --rescan yes 2>/dev/null |
        OWN=$name awk '{
            signal = $0; sub(/:.*/, "", signal)
            rest = substr($0, length(signal) + 2)
            security = rest; sub(/:.*/, "", security)
            name = substr(rest, length(security) + 2)
            if (name == "" || name == ENVIRON["OWN"] || name in seen) next
            seen[name] = 1
            lock = "other"
            if (security == "" || security == "--") lock = "open"
            else if (security ~ /802\.1X/) lock = "other"
            else if (security ~ /WPA[12]/) lock = "psk"
            else if (security ~ /WPA3/) lock = "sae"
            print signal "\t" lock "\t" name
        }' | sort -rn | head -20 >"$near.new"
    if [ -s "$near.new" ]; then mv "$near.new" "$near"; fi
}

# On a network that the Pi only joined, the app can be opened, and nothing else, such as SSH.
close_door() {
    door=closed
    nft -f - <<CONF
table inet firewalker
delete table inet firewalker
table inet firewalker {
    chain input {
        type filter hook input priority -10; policy accept;
        iifname "$card" ct state established,related accept
        iifname "$card" udp dport 68 accept
        iifname "$card" tcp dport { 80, 443 } accept
        iifname "$card" drop
    }
    chain forward {
        type filter hook forward priority -10; policy accept;
        iifname "$card" ct state established,related accept
        iifname "$card" drop
    }
}
CONF
}
open_door() {
    door=open
    nft delete table inet firewalker 2>/dev/null || true
}

# The door only opens once the other network is gone.
leave() {
    forget_address
    nmcli device disconnect "$card" >/dev/null 2>&1 || true
    nmcli connection delete "$joined" >/dev/null 2>&1 || true
    rm -f "$joined_file"
    if ! is_up "$card"; then open_door; fi
}

# A phone that was just at home still knows the address that the app's name leads to there. The Pi answers to it
# while it is only on its own. On another network, that address can be somebody else's.
keep_address() {
    if [ -n "$at_home" ] && ! is_joined; then ip address add "$at_home/32" dev lo label lo:home || true; fi
}
forget_address() { ip -4 address flush dev lo label lo:home >/dev/null 2>&1 || true; }

stop_own() {
    forget_address
    nmcli connection down "$own" >/dev/null 2>&1 || true
    iw dev "$own_card" del 2>/dev/null || true
}

# If its own cannot start, the Pi must not be left without the one at home, which `leave` keeps it from.
start_own() {
    if is_up "$card" && ! is_joined; then at_home=$(address); fi
    leave
    look
    if raise_own; then return 0; fi
    go_home || true
    return 1
}

# Both have to be on the same channel, as there is one radio.
raise_own() {
    stop_own
    channel=$(iw dev "$card" link | sed -n 's/.*freq: 24\([0-9][0-9]\).*/\1/p')
    if [ -n "$channel" ]; then channel=$(((channel - 7) / 5)); else channel=6; fi
    nmcli connection modify "$own" 802-11-wireless.channel "$channel"
    iw dev "$card" interface add "$own_card" type __ap || return 1
    nmcli device set "$own_card" managed yes >/dev/null 2>&1 || true
    # NetworkManager needs a moment to see the new card.
    for _ in 1 2 3; do
        if nmcli --wait 15 connection up "$own" >/dev/null 2>&1; then
            keep_address
            return 0
        fi
        sleep 1
    done
    return 1
}

go_home() {
    leave
    stop_own
    for one in $(homes); do
        if nmcli --wait 40 connection up "$one" >/dev/null 2>&1; then return 0; fi
    done
    return 1
}

# As NetworkManager wants a name in a file: each of its bytes as a number.
as_bytes() { printf %s "$1" | od -An -v -tu1 | tr -s ' \n' ';' | sed 's/^;//; s/;*$/;/'; }

# Join the network with this name and password, besides the Pi's own.
join() {
    lock=$(NAME=$1 awk -F '\t' '{ name = $0; sub(/^[^\t]*\t[^\t]*\t/, "", name) } name == ENVIRON["NAME"] { print $2 }' "$near")
    leave
    (
        umask 077
        mkdir -p "$(dirname "$joined_file")"
        {
            printf '[connection]\nid=%s\nuuid=%s\ntype=wifi\n' "$joined" "$(cat /proc/sys/kernel/random/uuid)"
            printf 'interface-name=%s\nautoconnect=false\n\n' "$card"
            printf '[wifi]\nmode=infrastructure\nband=bg\nssid=%s\n\n' "$(as_bytes "$1")"
            case $lock in
                psk) printf '[wifi-security]\nkey-mgmt=wpa-psk\n' ;;
                sae) printf '[wifi-security]\nkey-mgmt=sae\n' ;;
            esac
            if [ "$lock" != open ]; then
                printf 'psk=%s\n\n' "$(printf %s "$2" | sed 's/\\/\\\\/g; s/^ /\\s/')"
            fi
            printf '[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=disabled\n'
        } >"$joined_file"
    )
    # First the door, then the network.
    if close_door && nmcli connection load "$joined_file" >/dev/null 2>&1 &&
        nmcli --wait 45 connection up "$joined" >/dev/null 2>&1; then
        failed=
    else
        failed=$1
        leave
    fi
    # On another channel now, or cut off by the attempt.
    raise_own
}

# Nobody would be told if it went away under a phone that uses it.
is_used() { iw dev "$own_card" station dump | grep -q '^Station'; }

# Take what the app wants, so that a wish that comes meanwhile is not lost. The app can put anything there.
take_wish() {
    [ -e "$wish" ] || [ -L "$wish" ] || return 0
    rm -rf "$wish.taken"
    mv -T "$wish" "$wish.taken" 2>/dev/null || return 0
    if [ -f "$wish.taken" ] && [ ! -L "$wish.taken" ]; then timeout 2 head -c 200 "$wish.taken" || true; fi
    # There may be a password in it.
    rm -rf "$wish.taken"
}

# All addresses of the Pi, without how long they last. Asking for these is cheap, unlike asking NetworkManager.
addresses() { ip -4 -o address show | sed 's/ valid_lft.*//'; }

watch() {
    now=none
    # The addresses at the last look. After a change made here it is `unknown`, so that everything is looked at.
    before=unknown
    cabled=
    rounds=0
    busy=
    no_home=
    failed=
    alone=0
    since=0
    is_chosen=
    at_home=
    door=unknown
    # What was asked for before this began is out of date.
    rm -rf "$wish"
    # This may have been started again, as by an update, while phones use the app from the joined network.
    if is_joined; then is_chosen=yes; fi
    while true; do
        # Most of the time nothing changes. Asking NetworkManager each time took a fifth of a Pi 3's processor.
        seen=$(addresses)
        rounds=$((rounds + 1))
        if [ "$seen" != "$before" ] || [ "$rounds" -ge 10 ] || { [ "$now" = none ] && [ -z "$cabled" ]; }; then
            before=$seen
            rounds=0
            now=$(network)
            if [ "$now" = none ] && has_cable; then cabled=yes; else cabled=; fi
            if is_joined; then
                # Its own has to be there too, whatever became of it.
                if [ "$now" = none ] && raise_own; then now=own; fi
            elif [ "$door" != open ] && is_up "$card"; then
                # NetworkManager went home by itself. SSH has to work there.
                open_door
            fi
            tell "$now"
        fi
        asked=$(take_wish)
        if [ -n "$asked" ]; then
            no_home=
            failed=
            busy=yes
            # That may have changed since the last look.
            now=$(network)
            tell "$now"
            # The app's answer to the phone has to get there first.
            sleep 2
            case $asked in
                "own "*)
                    if [ "$now" != own ]; then
                        tell changing
                        if start_own; then is_chosen=yes; fi
                    fi
                    ;;
                "home "*)
                    is_chosen=
                    if [ "$now" != home ]; then
                        tell changing
                        if ! go_home; then
                            no_home=yes
                            start_own || true
                        fi
                    fi
                    ;;
                "look "*) look ;;
                "leave "*) if [ "$now" = own ]; then leave; fi ;;
                "join "*)
                    if [ "$now" = own ]; then
                        is_chosen=yes
                        password=$(printf '%s\n' "$asked" | sed -n 3p)
                        join "$(printf '%s\n' "$asked" | sed -n 2p)" "$password" || start_own || true
                        password=
                    fi
                    ;;
            esac
            asked=
            busy=
            before=unknown
            alone=0
            since=0
            continue
        fi
        if [ "$now" = none ] && [ -z "$cabled" ]; then alone=$((alone + 3)); else alone=0; fi
        if [ "$alone" -ge "$patience" ]; then
            alone=0
            since=0
            start_own || true
        fi
        # The router may only have taken longer to start than the Pi.
        if [ "$now" = home ]; then is_chosen=; fi
        if [ "$now" = own ] && [ -z "$is_chosen" ]; then since=$((since + 3)); else since=0; fi
        if [ "$since" -ge "$look_again" ]; then
            since=0
            if ! is_used; then
                if ! go_home; then start_own || true; fi
                before=unknown
            fi
        fi
        sleep 3
    done
}

case ${1:-} in
    setup)
        [ "$(id -u)" -eq 0 ] || { echo "Run it with sudo: sudo sh $0 setup" >&2; exit 1; }
        setup
        ;;
    watch) watch ;;
    name) lead_name ;;
    *) echo "sudo sh $0 setup" >&2; exit 2 ;;
esac
