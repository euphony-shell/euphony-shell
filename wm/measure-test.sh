#!/bin/bash
export EUPHONY_WM=$(dirname "$(realpath "$0")")/../target/measure/release/euphony-shell
echo "Frame times are written to the log every five seconds while something moves."
exec "$(dirname "$0")/run.sh" "${1:-10}"
