#!/bin/bash
here=$(dirname "$(realpath "$0")")
place=$(mktemp -d)
trap 'rm -rf "$place"' EXIT
mkdir -p "$place"/{programs,fake,data}
export CALLS=$place/calls
touch "$CALLS"
cp "$here/login/start" "$place/programs/"
echo moon > "$place/programs/account"
printf '#!/bin/sh\necho cosmic >> "$CALLS"\n' > "$place/fake/cosmic-greeter-start"
printf '#!/bin/sh\ncat >> "$CALLS.log"\n' > "$place/fake/logger"
printf '#!/bin/sh\necho "ui $*" >> "$CALLS"\n' > "$place/programs/euphony-ui"
chmod +x "$place"/fake/* "$place/programs/euphony-ui"
export PATH=$place/fake:$PATH EUPHONY_LOGIN_DATA=$place/data EUPHONY_LOGIN_PATIENCE=1
line=$(sed -n 's/^command = "\(.*\)"$/\1/p' "$here/login/euphony.toml")
line=${line//\/usr\/local\/lib\/euphony-login/$place/programs}

check() {
    if eval "$2"; then
        echo "ok: $1"
    else
        echo "FAILED: $1"
        cat "$CALLS" "$CALLS.log"
        exit 1
    fi
}

window_manager() {
    printf '#!/bin/bash\necho "wm $* $EUPHONY_LOGIN_ACCOUNT $XDG_CONFIG_HOME $$" >> "$CALLS"\n%s\n' "$1" \
        > "$place/programs/euphony-shell"
    chmod +x "$place/programs/euphony-shell"
    : > "$CALLS"
}

greet() {
    timeout 20 /bin/sh -c "exec $line"
}

cosmic() {
    grep -c '^cosmic$' "$CALLS"
}

until_true() {
    for _ in {1..60}; do
        eval "$1" && return
        sleep 0.1
    done
    return 1
}

ready='echo ready > "$EUPHONY_HEALTH_MARK"'
window_manager "$ready; sleep 1.5; exit 0"
greet
check "a login that works ends without COSMIC" '[ $? = 0 ] && [ "$(cosmic)" = 0 ]'
check "it knows the account and its own folder" 'grep -q "^wm login moon $place/data " "$CALLS"'

window_manager 'exit 1'
greet
check "a crash before it opens brings COSMIC once" '[ "$(cosmic)" = 1 ]'
check "and what greetd still holds is cancelled first" '[ "$(grep -v "^wm" "$CALLS" | head -1)" = "ui login cancel" ]'

window_manager "$ready; sleep 0.3; exit 3"
greet
check "giving up later brings COSMIC once" '[ "$(cosmic)" = 1 ]'

window_manager 'exec sleep 50'
greet
left=$(sed -n 's/^wm .* //p' "$CALLS")
check "a hang brings COSMIC and is ended" '[ "$(cosmic)" = 1 ] && ! kill -0 "$left" 2> /dev/null'

window_manager 'trap "" TERM; while :; do read -rt 1 <> <(:); done'
greet
left=$(sed -n 's/^wm .* //p' "$CALLS")
check "even one that refuses to end" '[ "$(cosmic)" = 1 ] && ! kill -0 "$left" 2> /dev/null'

for signal in TERM KILL; do
    window_manager "$ready; exec sleep 50"
    /bin/sh -c "exec $line" &
    job=$!
    until_true 'grep -q ^wm "$CALLS"'
    sleep 0.5
    left=$(sed -n 's/^wm .* //p' "$CALLS")
    kill -0 "$left" || exit 1
    kill -$signal "$job"
    wait "$job" 2> /dev/null
    check "nothing stays behind when greetd ends it with $signal" 'until_true "! kill -0 $left 2> /dev/null" && [ "$(cosmic)" = 0 ]'
done

mv "$place/programs/euphony-shell" "$place/programs/away"
: > "$CALLS"
greet
check "a missing program brings COSMIC" '[ "$(cosmic)" = 1 ]'
echo 'if then' >> "$place/programs/start"
: > "$CALLS"
greet 2> /dev/null
check "a damaged start brings COSMIC" '[ "$(cosmic)" = 1 ]'
rm "$place/programs/start"
: > "$CALLS"
greet 2> /dev/null
check "a missing start brings COSMIC" '[ "$(cosmic)" = 1 ]'
echo "every case ends at a login screen"

root=$place/root
home=$place/home
export EUPHONY_ROOT=$root SUDO_USER=moon
mkdir -p "$root"/{run,etc/greetd,usr/local/lib/euphony/current} "$home"
echo mine > "$root/etc/greetd/cosmic-greeter.toml"
window_manager 'exit 0'
rm -f "$place/programs/away"
cp "$place"/programs/euphony-* "$root/usr/local/lib/euphony/current/"
fake() {
    printf '#!/bin/bash\n%s\n' "$2" > "$place/fake/$1"
    chmod +x "$place/fake/$1"
}
fake getent "echo \"\$2:x:1:1::$home:/bin/sh\""
fake systemctl 'echo "systemctl $*" >> "$CALLS"'
fake systemd-run 'echo "systemd-run $*" >> "$CALLS"'
fake sudo 'while [[ $1 == -* ]]; do [ "$1" != -u ] || shift; shift; done; "$@"'
fake install 'words=(); while [ $# -gt 0 ]; do if [ "$1" = -o ]; then echo "owner $2 ${!#}" >> "$CALLS"; shift 2; else words+=("$1"); shift; fi; done; exec /usr/bin/install "${words[@]}"'
setup=$here/login/setup
switch=$root/etc/systemd/system/cosmic-greeter.service.d/euphony.conf
check "the switch waits for the files" '! "$setup" on 2> /dev/null && [ ! -e "$switch" ]'
check "installing places the files" '"$setup" install > /dev/null && [ -x "$root/usr/local/lib/euphony-login/start" ] && [ "$(cat "$root/usr/local/lib/euphony-login/account")" = moon ]'
check "each folder has its own owner" 'grep -qx "owner moon $root/var/lib/euphony-login/euphony" "$CALLS" && grep -qx "owner cosmic-greeter $root/var/lib/euphony-login/state" "$CALLS"'
check "the look is copied" 'grep -qx "ui login dress" "$CALLS"'
check "installing does not turn it on" '[ ! -e "$switch" ] && "$setup" status | grep -q "is off"'
check "a trial uses terminal 8" '"$setup" try > /dev/null && grep -qx "vt = \"8\"" "$root/run/euphony-login-trial.toml" && grep -q "^systemd-run .*greetd" "$CALLS"'
"$setup" end > /dev/null
check "it can be broken and mended" '"$setup" break missing > /dev/null && ! "$setup" on 2> /dev/null && "$setup" try > /dev/null && "$setup" end > /dev/null && "$setup" install > /dev/null'
check "the switch goes on and off" '"$setup" on > /dev/null && [ -s "$switch" ] && "$setup" off > /dev/null && [ ! -e "$switch" ]'
"$setup" on > /dev/null
rm -r "$root/usr/local/lib/euphony"
check "removing leaves nothing but COSMIC" '"$setup" remove > /dev/null && [ "$(cd "$root" && find . -type f)" = ./etc/greetd/cosmic-greeter.toml ]'
echo "the installer keeps to its own files"
