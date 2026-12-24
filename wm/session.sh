#!/bin/bash
here=$(dirname "$(realpath "$0")")
if [ "$1" != inside ]; then
    exec "${SHELL:-/bin/sh}" -l -c 'exec "$0" inside' "$here/session.sh"
fi
cd "$here/.." || exit 1
wm=$(realpath -m "${EUPHONY_WM:-target/measure/release/euphony-shell}")
log=$PWD/target/euphony-shell.log
names="WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE DCONF_PROFILE"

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

[ "$(stat -c %s "$log" 2> /dev/null || echo 0)" -lt 5000000 ] || mv "$log" "$log.old"
echo "=== $(date '+%F %T')" >> "$log"
trap forget_session EXIT
trap 'exit 1' TERM HUP INT
forget_session
export PATH=$PWD/target/release:$PATH
systemd-inhibit --what=handle-power-key --who="Euphony Shell" --why="The power key wakes the laptop" --mode=block \
    "$wm" 2>> "$log"
code=$?
echo "exit $code" >> "$log"
exit $code
