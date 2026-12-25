#!/bin/bash
here=$(dirname "$(realpath "$0")")
place=$(mktemp -d)
trap 'rm -rf "$place"' EXIT
mkdir -p "$place"/{fake,run,home,source/wm,source/target/release}
cp "$here"/{session.sh,euphony,phone.sh,freeze-test.sh} "$place/source/wm/"
unset EUPHONY_WM
export HOME=$place/home XDG_DATA_HOME=$place/home/share XDG_RUNTIME_DIR=$place/run
export PATH=$place/fake:$PATH CALLS=$place/calls
store=$XDG_DATA_HOME/euphony
session=$place/source/wm/session.sh
euphony=$place/source/wm/euphony

for name in systemctl gdbus loginctl; do
    printf '#!/bin/bash\necho "%s $*" >> "$CALLS"\n' "$name" > "$place/fake/$name"
done
printf '#!/bin/bash\nexit 1\n' > "$place/fake/pgrep"
printf '#!/bin/bash\nwhile [[ $1 == --* ]]; do shift; done\n"$@"\n' > "$place/fake/systemd-inhibit"
chmod +x "$place"/fake/*

check() {
    if eval "$2"; then
        echo "ok: $1"
    else
        echo "FAILED: $1"
        tail -n 20 "$store/euphony-shell.log" "$store/history"
        exit 1
    fi
}

build() {
    printf '#!/bin/bash\necho started >> "$CALLS.%s"\n%s\n' "$1" "$2" > "$place/source/target/release/euphony-shell"
    echo "$1" > "$place/source/target/release/euphony-ui"
    chmod +x "$place"/source/target/release/*
    "$euphony" save > /dev/null || exit 1
    basename "$(readlink "$store/current")"
    sleep 1.1
}

starts() {
    wc -l < "$CALLS.$1" 2> /dev/null || echo 0
}

until_true() {
    for _ in {1..80}; do
        eval "$1" && return
        sleep 0.1
    done
    return 1
}

stay='echo open > "$EUPHONY_LOCK_STATE"; (read -rt 2 <> <(:); [ "$(cut -d" " -f3 "/proc/$$/stat")" = T ] || : > "$EUPHONY_HEALTH_MARK") & read -rt 40 <> <(:)'
locked='echo locked > "$EUPHONY_LOCK_STATE"; sleep 0.2; exit 134'

good=$(build good "$stay")
check "a build is saved and chosen" '[ -x "$store/versions/$good/euphony-shell" ]'
check "saving the same build again changes nothing" '"$euphony" save | grep -q "already saved"'

"$session" inside &
job=$!
check "a version that keeps running becomes healthy" 'until_true "[ -e $store/versions/$good/healthy ]"'
check "status names it" '"$euphony" status | grep -q "running: $good"'
kill -SEGV "$(cat "$place/run/euphony-session/wm")"
check "a single crash starts the same version again" 'until_true "[ \$(starts good) = 2 ]"'
sleep 0.5
"$euphony" restart > /dev/null
check "restart starts it again" 'until_true "[ \$(starts good) = 3 ]"'
sleep 0.5

bad=$(build bad 'exit 134')
"$euphony" restart > /dev/null
check "three crashes bring the healthy version back" 'until_true "[ \$(starts good) = 4 ]"'
check "the bad version was tried three times" '[ "$(starts bad)" = 3 ]'
check "it is marked as broken" '[ -e "$store/versions/$bad/broken" ]'
check "the user is told about it" 'until_true "grep -q \"older version\" $CALLS"'
sleep 0.5
"$euphony" login > /dev/null
check "login ends the session" 'until_true "! kill -0 $job 2> /dev/null"'
check "login does not count as a crash" '[ "$(grep -c "$good crashed" "$store/history")" = 1 ]'
check "status works without a session" '"$euphony" status | grep -q "No desktop"'
check "restart refuses without a session" '! "$euphony" restart 2> /dev/null'

shut=$(build shut "$locked")
"$session" inside
check "a crash behind the lock never starts again" '[ "$(starts shut)" = 1 ]'
half=$(build half ': > "$EUPHONY_LOCK_STATE"; exit 134')
"$session" inside
check "an unreadable lock state counts as locked" '[ "$(starts half)" = 1 ]'

mute=$(build mute 'sleep 10.5; exit 134')
"$session" inside
check "a version that never tells its lock state counts as locked" '[ "$(starts mute)" = 1 ]'

left=$(build left 'exit 0')
"$session" inside
check "leaving on purpose ends the session" '[ "$(starts left)" = 1 ]'
"$euphony" back > /dev/null
check "back chooses the last healthy version" '[ "$(basename "$(readlink "$store/current")")" = "$good" ]'
"$euphony" use "$left" > /dev/null
check "use chooses any version" '[ "$(basename "$(readlink "$store/current")")" = "$left" ]'
check "unknown versions are refused" '! "$euphony" use ../.. 2> /dev/null && ! "$euphony" use nothing 2> /dev/null'

last=$(build last 'exit 1')
rm "$store/versions/$good/healthy"
"$session" inside
check "without a healthy version the login screen returns" '[ "$(starts last)" = 3 ]'

touch "$store/versions/$good/healthy"
mkdir -p "$place/run/euphony-session"
echo "$shut" > "$place/run/euphony-session/version"
for number in 1 2 3 4; do
    build "filler$number" 'exit 0' > /dev/null
done
check "the running version is never removed" '[ -e "$store/versions/$shut" ]'
newest=$(build newest 'exit 0')
check "old builds are removed, healthy ones stay" \
    '[ -e "$store/versions/$good" ] && [ ! -e "$store/versions/$bad" ] && [ -e "$store/versions/$newest" ]'

frozen() {
    [ "$(cut -d' ' -f3 "/proc/$(cat "$place/run/euphony-session/wm")/stat" 2> /dev/null)" = T ]
}

running() {
    [ "$(cat "$place/run/euphony-session/version")" = "$1" ] && ! frozen
}

"$euphony" use "$newest" > /dev/null
"$euphony" use "$good" > /dev/null
touch "$store/versions/$good/healthy"
"$session" inside &
job=$!
until_true 'running "$good"'
sleep 0.5
stuck=$("$place/source/wm/freeze-test.sh" 1 60)
"$euphony" use "$stuck" > /dev/null
check "a version can freeze on purpose" 'until_true frozen'
check "a frozen version still looks alive" '"$euphony" status | grep -q "running: $stuck"'
SSH_ORIGINAL_COMMAND=back "$store/phone.sh" > /dev/null
check "the phone brings the healthy version back" 'until_true "running $good"'
sleep 0.5
stuck=$("$place/source/wm/freeze-test.sh" 1 2)
"$euphony" use "$stuck" > /dev/null
until_true frozen
sleep 5
check "without the phone it comes back by itself" 'until_true "running $good"'
check "a frozen version never becomes healthy" '! ls "$store"/versions/*-freezes/healthy > /dev/null 2>&1'
sleep 0.5
"$euphony" login > /dev/null
until_true '! kill -0 $job 2> /dev/null'
"$euphony" use "$newest" > /dev/null

echo 'if then' >> "$place/source/wm/session.sh"
check "a damaged script is never saved" '! "$euphony" save 2> /dev/null && bash -n "$store/session.sh"'
check "a damaged source folder does not stop the login" \
    '"$session" inside && [ "$(starts newest)" = 1 ]'
