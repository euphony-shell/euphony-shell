#!/bin/bash
here=$(dirname "$(realpath "$0")")
place=$(mktemp -d)
trap 'rm -rf "$place"' EXIT
mkdir -p "$place"/{fake,run,home,source/wm/src,source/src,source/core/src,source/share/src,source/target/release}
cp -r "$here"/{session.sh,euphony,euphony.desktop,phone.sh,freeze-test.sh,apps,portal,login} "$place/source/wm/"
cp -r "$here/../core/shell" "$place/source/core/"
unset EUPHONY_WM
export HOME=$place/home XDG_DATA_HOME=$place/home/.local/share XDG_RUNTIME_DIR=$place/run
export EUPHONY_ROOT=$place/root SUDO_USER=moon
export XDG_CONFIG_HOME=$place/home/config
export PATH=$place/fake:$PATH CALLS=$place/calls
store=$XDG_DATA_HOME/euphony
programs=$EUPHONY_ROOT/usr/local/lib/euphony
session=$programs/session.sh
source=$place/source/wm/euphony
euphony=$EUPHONY_ROOT/usr/local/bin/euphony

for name in systemctl gdbus loginctl; do
    printf '#!/bin/bash\necho "%s $*" >> "$CALLS"\n' "$name" > "$place/fake/$name"
done
printf '#!/bin/bash\nexit 1\n' > "$place/fake/pgrep"
printf '#!/bin/bash\nwhile [[ $1 == --* ]]; do shift; done\n"$@"\n' > "$place/fake/systemd-inhibit"
printf '#!/bin/bash\necho "moon:x:1:1::%s:/bin/sh"\n' "$HOME" > "$place/fake/getent"
printf '#!/bin/bash\nwhile [[ $1 == -* ]]; do [ "$1" != -u ] || shift; shift; done\n"$@"\n' > "$place/fake/sudo"
for name in cp tar; do
    printf '#!/bin/bash\n[ ! -e "%s/full" ] || exit 1\nexec /usr/bin/%s "$@"\n' "$place" "$name" > "$place/fake/$name"
done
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
    printf '#!/bin/bash\necho "%s $*" >> "$CALLS"\n' "$1" > "$place/source/target/release/euphony-ui"
    cp "$place"/source/target/release/euphony-{ui,core}
    cp "$place"/source/target/release/euphony-{ui,share}
    chmod +x "$place"/source/target/release/*
    "$source" save > /dev/null && "$source" install > /dev/null || exit 1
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

stay='echo "portals $XDG_DESKTOP_PORTAL_DIR" >> "$CALLS"; echo open > "$EUPHONY_LOCK_STATE"; (read -rt 2 <> <(:); [ "$(cut -d" " -f3 "/proc/$$/stat")" = T ] || : > "$EUPHONY_HEALTH_MARK") & read -rt 40 <> <(:)'
locked='echo locked > "$EUPHONY_LOCK_STATE"; sleep 0.2; exit 134'

good=$(build good "$stay")
check "a build is saved and chosen" '[ -x "$programs/versions/$good/euphony-shell" ]'
entry=$XDG_DATA_HOME/applications/euphony-symmetry.desktop
check "its applications appear in Orbit" 'grep -q "^Exec=euphony-ui symmetry$" "$entry" && [ -f "$(sed -n s/^Icon=//p "$entry")" ]'
openers=$XDG_CONFIG_HOME/euphony-mimeapps.list
opener=$(sed -n "s/^Exec=\(.*\) index %f$/\1/p" "$XDG_DATA_HOME/applications/euphony-index.desktop")
check "Index is found without the search path" '[ "$opener" = "$store/current/euphony-ui" ] && [ -x "$opener" ]'
terminal=$(sed -n "s/^Exec=//p" "$XDG_DATA_HOME/applications/euphony-core.desktop")
check "Core is saved with it" '[ "$terminal" = "$store/current/euphony-core" ] && [ -x "$terminal" ]'
check "sharing and the shell file are saved with it" '[ -x "$store/current/euphony-share" ] && [ -r "$store/portals/euphony.portal" ] && [ -r "$programs/core.zsh" ]'
check "folders open in Index, but only in Euphony" 'grep -q "^inode/directory=euphony-index.desktop$" "$openers" && [ ! -e "$XDG_CONFIG_HOME/mimeapps.list" ]'
wanted=$(wc -l < "$openers")
printf '[Default Applications]\ninode/directory=mine.desktop\n' > "$openers"
check "another choice is kept" '"$source" install > /dev/null 2>&1; "$source" save > /dev/null && "$source" install > /dev/null && [ "$(grep "^inode/directory=" "$openers")" = "inode/directory=mine.desktop" ]'
check "and what was missing is added once" '"$source" save > /dev/null && "$source" install > /dev/null && [ "$(wc -l < "$openers")" = "$wanted" ] && [ -z "$(cut -d= -f1 "$openers" | sort | uniq -d)" ]'
check "installing the same build again adds no version" '[ "$(ls "$programs/versions")" = "$good" ]'
check "the login screen starts the installed session" 'grep -qx "Exec=$session" "$EUPHONY_ROOT/usr/share/wayland-sessions/euphony.desktop"'
"$source" save > /dev/null
check "saving alone changes nothing that runs" '[ "$(ls "$programs/versions")" = "$good" ] && "$euphony" status | grep -q "^Waiting for sudo"'
saved=$(cat "$store/ready/version")
touch "$place/full"
check "a save without room keeps the build before" '! "$source" save 2> /dev/null && [ "$(cat "$store/ready/version")" = "$saved" ]'
check "an install without room changes nothing" '! "$source" install 2> /dev/null && [ "$(ls "$programs/versions")" = "$good" ] && [ -x "$session" ]'
rm "$place/full"
echo cut >> "$store/ready/programs/euphony-core"
check "a program that changed after it was saved is refused" '! "$source" install 2> /dev/null && [ "$(ls "$programs/versions")" = "$good" ]'
for name in src wm/src core/src share/src; do
    sleep 0.01
    touch "$place/source/$name/new.rs"
    check "a build older than $name is not saved" '! "$source" save 2> /dev/null'
    rm "$place/source/$name/new.rs"
done
"$source" save > /dev/null
ln -s /etc/hostname "$store/ready/apps/away"
check "a package that points elsewhere is refused" '! "$source" install 2> /dev/null && [ ! -e "$programs/apps/away" ]'
rm "$store/ready/apps/away"
chmod u+s "$store/ready/programs/euphony-ui"
check "special permissions are left behind" '"$source" install > /dev/null && [ -z "$(find "$programs" -perm /7000)" ] && [ "$(ls "$programs/versions")" = "$good" ]'
chmod u-s "$store/ready/programs/euphony-ui"
echo ../../away > "$store/ready/version"
check "so is one with a strange name" '! "$source" install 2> /dev/null && [ "$(ls "$programs/versions")" = "$good" ]'
rm -r "$store/ready"
check "without a saved build nothing is installed" '! "$source" install 2> /dev/null && [ -x "$session" ]'
for name in session.sh euphony phone.sh; do echo old > "$store/$name"; done
"$source" save > /dev/null && "$source" install > /dev/null
check "older places lead to the installed scripts" '[ "$(realpath "$store/phone.sh")" = "$programs/phone.sh" ] && [ "$(realpath "$store/session.sh")" = "$session" ]'

"$session" inside &
job=$!
check "a version that keeps running becomes healthy" 'until_true "[ -e $store/healthy/$good ]"'
check "the session knows who shares its screens" 'grep -qx "portals $store/portals" "$CALLS" && [ -r "$store/portals/gtk.portal" ]'
check "status names it" '"$euphony" status | grep -q "running: $good"'
guests=$place/run/euphony-session/guests
check "unknown desktops cannot be called in" '! "$euphony" call nothing 2> /dev/null && ! "$euphony" call 2> /dev/null && [ ! -e "$guests" ]'
if [ -e /usr/share/wayland-sessions/cosmic.desktop ]; then
    "$euphony" call cosmic > /dev/null
    "$euphony" call COSMIC > /dev/null
    check "another desktop is called in once" '[ "$(cat "$guests")" = COSMIC ]'
    check "status tells who is called in" '"$euphony" status | grep -q "Called in: COSMIC"'
    "$euphony" dismiss > /dev/null
    check "and leaves when it is told to" '[ ! -e "$guests" ]'
fi
echo COSMIC > "$guests"
found=$place/run/euphony-session/mode
printf power-saver > "$found"
kill -SEGV "$(cat "$place/run/euphony-session/wm")"
check "a single crash starts the same version again" 'until_true "[ \$(starts good) = 2 ]"'
check "and tells what happened" 'until_true "grep -q \"started again\" $CALLS"'
sleep 0.5
"$euphony" restart > /dev/null
check "restart starts it again" 'until_true "[ \$(starts good) = 3 ]"'
check "and the session script stays the same process" 'kill -0 "$job" && [ "$(cat "$place/run/euphony-session/session")" = "$job" ]'
check "a new start leaves the guests behind" '[ ! -e "$guests" ]'
check "but it remembers the power mode from before" '[ -s "$found" ] && ! grep -q "mode power-saver" "$CALLS"'
sleep 0.5

sed -i '2i echo "fresh script" >> "$CALLS"' "$session"
"$euphony" restart > /dev/null
check "restart takes the newest session script" 'until_true "grep -q \"fresh script\" $CALLS" && until_true "[ \$(starts good) = 4 ]"'
sleep 0.5
echo 'if then' >> "$session"
"$euphony" restart > /dev/null
check "a damaged one is left alone" 'until_true "[ \$(starts good) = 5 ]" && [ "$(grep -c "fresh script" "$CALLS")" = 1 ]'
sleep 0.5

bad=$(build bad 'exit 134')
"$euphony" restart > /dev/null
check "three crashes bring the healthy version back" 'until_true "[ \$(starts good) = 6 ]"'
check "the bad version was tried three times" '[ "$(starts bad)" = 3 ]'
check "it is marked as broken" '[ -e "$store/broken/$bad" ]'
check "the user is told about it" 'until_true "grep -q \"older version\" $CALLS"'
sleep 0.5
"$euphony" login > /dev/null
check "login ends the session" 'until_true "! kill -0 $job 2> /dev/null"'
check "the power mode from before returns" 'grep -q "^good mode power-saver$" "$CALLS" && [ ! -e "$found" ]'
check "login does not count as a crash" '[ "$(grep -c "$good crashed" "$store/history")" = 1 ]'
check "status works without a session" '"$euphony" status | grep -q "No desktop"'
check "nobody is called in without a session" '! "$euphony" call cosmic 2> /dev/null'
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
"$euphony" unlock > /dev/null
check "unlock asks the saved components" 'tail -n 1 "$CALLS" | grep -q " unlock$"'
check "unknown versions are refused" '! "$euphony" use ../.. 2> /dev/null && ! "$euphony" use nothing 2> /dev/null'

last=$(build last 'exit 1')
rm "$store/healthy/$good"
"$session" inside
check "without a healthy version the login screen returns" '[ "$(starts last)" = 3 ]'

touch "$store/healthy/$good"
mkdir -p "$place/run/euphony-session"
echo "$shut" > "$place/run/euphony-session/version"
for number in 1 2 3 4; do
    build "filler$number" 'exit 0' > /dev/null
done
check "the running version is never removed" '[ -e "$programs/versions/$shut" ]'
newest=$(build newest 'exit 0')
check "old builds are removed, healthy ones stay" \
    '[ -e "$programs/versions/$good" ] && [ ! -e "$programs/versions/$bad" ] && [ -e "$programs/versions/$newest" ]'

frozen() {
    [ "$(cut -d' ' -f3 "/proc/$(cat "$place/run/euphony-session/wm")/stat" 2> /dev/null)" = T ]
}

running() {
    [ "$(cat "$place/run/euphony-session/version")" = "$1" ] && ! frozen
}

"$euphony" use "$newest" > /dev/null
"$euphony" use "$good" > /dev/null
touch "$store/healthy/$good"
"$session" inside &
job=$!
until_true 'running "$good"'
sleep 0.5
stuck=$("$place/source/wm/freeze-test.sh" 1 60 "$good")
"$euphony" use "$stuck" > /dev/null
check "a version can freeze on purpose" 'until_true frozen'
check "a frozen version still looks alive" '"$euphony" status | grep -q "running: $stuck"'
SSH_ORIGINAL_COMMAND=back "$programs/phone.sh" > /dev/null
check "the phone brings the healthy version back" 'until_true "running $good"'
sleep 0.5
stuck=$("$place/source/wm/freeze-test.sh" 1 2 "$good")
"$euphony" use "$stuck" > /dev/null
until_true frozen
sleep 5
check "without the phone it comes back by itself" 'until_true "running $good"'
check "a frozen version never becomes healthy" '! ls "$store"/healthy/*-freezes > /dev/null 2>&1'
sleep 0.5
"$euphony" login > /dev/null
until_true '! kill -0 $job 2> /dev/null'
"$euphony" use "$newest" > /dev/null

echo 'if then' >> "$place/source/wm/session.sh"
check "a damaged script is never saved" '! "$source" save 2> /dev/null && bash -n "$session"'
echo 'if then' >> "$store/ready/session.sh"
check "or installed" '! "$source" install 2> /dev/null && bash -n "$session"'
before=$(starts good)
rm "$store/current"
"$session" inside
check "a lost choice means the newest version" '[ "$(starts newest)" = 1 ]'
mkdir -p "$store/fake" && cp "$programs/versions/$good"/* "$store/fake/"
ln -sfn "$store/fake" "$store/current"
"$session" inside
check "a choice outside the installed versions is ignored" '[ "$(starts newest)" = 2 ] && [ "$(starts good)" = "$before" ]'
rm "$store/current"
mv "$store/euphony-shell.log" "$place/kept.log"
mkdir "$store/euphony-shell.log"
"$session" inside 2> /dev/null
check "a log that cannot be written never keeps the desktop away" '[ "$(starts newest)" = 3 ]'
rmdir "$store/euphony-shell.log"
mv "$place/kept.log" "$store/euphony-shell.log"
"$euphony" remove > /dev/null
check "removing leaves only what belongs to the user" '[ -z "$(find "$EUPHONY_ROOT" ! -type d)" ] && [ -s "$store/history" ]'
