#!/bin/bash
cd "$(dirname "$0")/.." || exit 1
minutes=${1:-5}
wm=$(realpath -m "${EUPHONY_WM:-target/release/euphony-shell}")
log=$PWD/target/euphony-shell.log

[[ $minutes =~ ^[1-9][0-9]*$ ]] || { echo "Usage: wm/run.sh [MINUTES]"; exit 1; }
[ -x "$wm" ] || { echo "Build it first: cargo build --release"; exit 1; }
if pgrep -u "$USER" -x cosmic-session > /dev/null; then
    echo "COSMIC is still running. Log out first, then try again."
    exit 1
fi
[ "$(tty)" = /dev/tty3 ] || { echo "Run this from Ctrl+Alt+F3."; exit 1; }

export PATH=$PWD/target/release:$PATH
echo "Euphony Shell starts now and stops by itself after $minutes minutes."
echo "Leave earlier with Ctrl+Alt+Backspace."
sudo -v || exit 1
sudo systemctl stop euphony-safety.timer 2> /dev/null
sudo systemd-run --quiet --unit=euphony-safety --on-active=$((minutes * 60 + 30)) systemctl start cosmic-greeter || {
    echo "The safety timer could not be set, nothing was changed."
    exit 1
}
login_screen=1
back_to_login() {
    sudo systemctl start cosmic-greeter && sudo systemctl stop euphony-safety.timer
    sudo chvt "$login_screen"
}
trap back_to_login EXIT
sudo systemctl stop cosmic-greeter || exit 1
sleep 2

echo "=== $(date '+%F %T')" >> "$log"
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
systemd-inhibit --what=handle-power-key --who="Euphony Shell" --why="The power key wakes the laptop" --mode=block \
    timeout -k 5 "$((minutes * 60))" "$wm" 2>> "$log"
echo "exit $?" >> "$log"
sync
echo "Finished. The login screen returns now, the log is in $log"
sleep 2
