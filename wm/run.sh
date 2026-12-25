#!/bin/bash
cd "$(dirname "$0")/.." || exit 1
minutes=$1
wm=$(realpath -m "${EUPHONY_WM:-target/release/euphony-shell}")
log=${XDG_DATA_HOME:-$HOME/.local/share}/euphony/euphony-shell.log

[[ -z $minutes || $minutes =~ ^[1-9][0-9]*$ ]] || { echo "Usage: wm/run.sh [MINUTES]"; exit 1; }
[ -x "$wm" ] || { echo "Build it first: cargo build --release"; exit 1; }
if pgrep -u "$USER" -x cosmic-session > /dev/null; then
    echo "COSMIC is still running. Log out first, then try again."
    exit 1
fi
[ "$(tty)" = /dev/tty3 ] || { echo "Run this from Ctrl+Alt+F3."; exit 1; }

mkdir -p "$(dirname "$log")"
export EUPHONY_WM=$wm
limit=()
if [ -n "$minutes" ]; then
    limit=(timeout -k 5 "$((minutes * 60))")
    echo "Euphony Shell starts now and stops by itself after $minutes minutes."
else
    echo "Euphony Shell starts now and runs until you leave."
fi
echo "Leave with Ctrl+Alt+Backspace."
sudo -v || exit 1
sudo systemd-run --quiet --collect --unit=euphony-return \
    sh -c "tail --pid=$$ -f /dev/null; systemctl start cosmic-greeter; chvt 1" || {
    echo "The way back to the login screen could not be set, nothing was changed."
    exit 1
}
sudo systemctl stop cosmic-greeter || exit 1
sleep 2

(
    sleep 30
    pid=$(pgrep -u "$USER" -x euphony-shell) || exit
    grep -E '^(Rss|Pss|Pss_Anon|Pss_File|Pss_Shmem):' "/proc/$pid/smaps_rollup" >> "$log"
    awk '/^[0-9a-f]+-[0-9a-f]+ / { name = $6 == "" ? "[anonymous]" : $6 }
         /^Pss:/ { size[name] += $2 }
         END { for (name in size) print size[name], "kB", name }' "/proc/$pid/smaps" |
        sort -rn | head -12 >> "$log"
    grep -hE '^drm-(driver|client-id|resident-)' /proc/"$pid"/fdinfo/* 2> /dev/null | sort -u >> "$log"
    nvidia-smi --query-compute-apps=pid,used_memory --format=csv,noheader >> "$log" 2>&1
    nvidia-smi --query-gpu=memory.used --format=csv,noheader >> "$log" 2>&1
) &
"${limit[@]}" wm/session.sh inside
sync
echo "Finished. The login screen returns now, the log is in $log"
sleep 2
