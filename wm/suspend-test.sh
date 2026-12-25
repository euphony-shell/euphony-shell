#!/bin/bash
rounds=${1:-10}
log=${XDG_DATA_HOME:-$HOME/.local/share}/euphony/euphony-shell.log
asleep=25
awake=15

[[ $rounds =~ ^[1-9][0-9]*$ ]] || { echo "Usage: wm/suspend-test.sh [ROUNDS]"; exit 1; }
[ "$XDG_CURRENT_DESKTOP" = Euphony ] || { echo "Run this from a terminal inside Euphony Shell."; exit 1; }
sudo -v || exit 1

for ((round = 1; round <= rounds; round++)); do
    echo "Round $round of $rounds: sleeping now, waking by itself."
    before=$(cat /sys/power/suspend_stats/success)
    sudo rtcwake -m no -s "$asleep" > /dev/null || { echo "The wake alarm could not be set."; exit 1; }
    systemctl suspend || exit 1
    sleep "$awake"
    after=$(cat /sys/power/suspend_stats/success)
    if [ "$after" -le "$before" ]; then
        echo "The laptop did not sleep in round $round." | tee -a "$log"
        exit 1
    fi
    echo "suspend round $round finished" >> "$log"
done
echo "All $rounds rounds finished. Check both screens, then leave with Ctrl+Alt+Backspace."
