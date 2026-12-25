#!/bin/bash
here=$(dirname "$(realpath "$0")")
allowed=(${1:-status restart back login})
for command in "${allowed[@]}"; do
    [ "$SSH_ORIGINAL_COMMAND" != "$command" ] || exec "$here/euphony" "$command"
done
echo "Only ${allowed[*]} can be used with this key." >&2
exit 1
