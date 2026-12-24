#!/bin/bash
export EUPHONY_WM=$(dirname "$(realpath "$0")")/../target/sabotage/release/euphony-shell
export EUPHONY_BREAK="HDMI-A-1@15-15.12 HDMI-A-1@30 eDP-1@50"
echo "After 15 seconds the monitor stumbles once and recovers."
echo "After 30 seconds the monitor fails for good and its windows move to the laptop."
echo "After 50 seconds the laptop screen fails too and the login screen returns."
exec "$(dirname "$0")/run.sh" 2
