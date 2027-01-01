#!/bin/bash
here=$(dirname "$(realpath "$0")")
store=$(realpath -m "${XDG_DATA_HOME:-$HOME/.local/share}/euphony")
if [ -z "$EUPHONY_WM" ] && [ ! -d "$here/versions" ]; then
    for place in /usr/local/lib/euphony "$store"; do
        [ ! -x "$place/session.sh" ] || exec "$place/session.sh" "$@"
    done
fi
if [ "$1" != inside ]; then
    exec "${SHELL:-/bin/sh}" -l -c 'exec "$0" inside' "$here/session.sh"
fi

crash_limit=3
crash_window=60
start_time=10
run=${XDG_RUNTIME_DIR:-/run/user/$UID}/euphony-session
log=$store/euphony-shell.log
names="WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE DCONF_PROFILE XDG_DESKTOP_PORTAL_DIR"
plain_path=$PATH
mkdir -p "$store" "$run" || exit 1
cd "$HOME" || exit 1
shopt -s execfail
[ "$(stat -c %s "$log" 2> /dev/null || echo 0)" -lt 5000000 ] || mv "$log" "$log.old"
{ : >> "$log"; } 2> /dev/null || log=/dev/null

for _ in {1..20}; do
    pgrep -u "$USER" -x cosmic-session > /dev/null || break
    sleep 0.25
done
if pgrep -u "$USER" -x 'cosmic-session|euphony-shell' > /dev/null; then
    echo "$(date '+%F %T') another session is still running" >> "$log"
    exit 1
fi

forget_session() {
    systemctl --user unset-environment $names
    systemctl --user stop xdg-desktop-portal.service xdg-desktop-portal-gtk.service
} 2>> "$log"

finish() {
    [ ! -s "$run/mode" ] || "$tools/euphony-ui" mode "$(cat "$run/mode")" 2>> "$log"
    rm -f "$run"/{session,wm,version,request,lock,guests,mode}
    forget_session
}

share_portals() {
    local own=$store/portals name
    unset XDG_DESKTOP_PORTAL_DIR
    [ -r "$own/euphony.portal" ] || return
    for name in gtk gnome-keyring; do
        cp "/usr/share/xdg-desktop-portal/portals/$name.portal" "$own/" || return
    done
    export XDG_DESKTOP_PORTAL_DIR=$own
} 2>> "$log"

chosen() {
    local name
    for name in "$(readlink "$store/current")" "$(readlink "$here/current")"; do
        name=${name##*/}
        [ -z "$name" ] || [ ! -x "$here/versions/$name/euphony-shell" ] || {
            echo "$name"
            return
        }
    done
    return 1
}

choose() {
    if [ -n "$EUPHONY_WM" ]; then
        version=development
        wm=$(realpath -m "$EUPHONY_WM")
        tools=$(realpath -m "$here/../target/release")
    elif version=$(chosen); then
        tools=$here/versions/$version
        wm=$tools/euphony-shell
    else
        version=unsaved
        tools=$(realpath -m "$here/../target/release")
        wm=$tools/euphony-shell
    fi
}

record() {
    echo "$(date '+%F %T') $*" | tee -a "$store/history" >> "$log"
}

announce() {
    gdbus wait --session --timeout 20 org.freedesktop.Notifications &&
        gdbus call --session --dest org.freedesktop.Notifications \
            --object-path /org/freedesktop/Notifications \
            --method org.freedesktop.Notifications.Notify \
            Euphony 0 "" "$1" "$2" "[]" "{}" 15000
} > /dev/null 2>&1

trap finish EXIT
trap 'exit 1' TERM HUP INT
echo $$ > "$run/session"
export EUPHONY_LOCK_STATE=$run/lock
export EUPHONY_INSTALLED=$here/versions
mkdir -p "$store/healthy"
share_portals
crashes=()
news=()
while true; do
    choose
    rm -f "$run"/{wm,request,lock,guests}
    echo "$version" > "$run/version"
    echo "=== $(date '+%F %T') $version" >> "$log"
    forget_session
    export EUPHONY_HEALTH_MARK=
    [ ! -d "$here/versions/$version" ] || EUPHONY_HEALTH_MARK=$store/healthy/$version
    [ "${#news[@]}" = 0 ] || announce "${news[@]}" &
    news=()
    begun=$SECONDS
    PATH=$tools:$plain_path systemd-inhibit --what=handle-power-key --who="Euphony Shell" \
        --why="The power key wakes the laptop" --mode=block \
        sh -c 'echo $$ > "$0"; exec "$1"' "$run/wm" "$wm" 2>> "$log"
    code=$?
    echo "exit $code" >> "$log"
    request=$(cat "$run/request" 2> /dev/null)
    lock=$(cat "$run/lock" 2> /dev/null || echo silent)
    [ "$lock" != silent ] || [ $((SECONDS - begun)) -ge "$start_time" ] || lock=open

    [ "$request" != login ] || exit 0
    if [ "$request" != restart ]; then
        [ "$code" != 0 ] || exit 0
        [ -z "$EUPHONY_WM" ] || exit "$code"
        record "$version crashed with exit code $code"
    fi
    if [ "$lock" != open ]; then
        record "the screen was locked, so the login screen returns"
        exit "$code"
    fi
    if [ "$request" = restart ]; then
        crashes=()
        if bash -n "$here/session.sh"; then
            exec "$here/session.sh" inside
        fi 2>> "$log"
        continue
    fi

    now=$(date +%s)
    recent=("$now")
    for crash in "${crashes[@]}"; do
        [ $((now - crash)) -ge "$crash_window" ] || recent+=("$crash")
    done
    crashes=("${recent[@]}")
    news=("Euphony stopped and started again" "Everything that was open has been closed.")
    if [ "${#crashes[@]}" -ge "$crash_limit" ]; then
        returned=$("$here/euphony" fall-back "$version") || exit "$code"
        news=("Euphony went back to an older version" "The newer one kept crashing. This is $returned.")
        crashes=()
    fi
    sleep 1
done
