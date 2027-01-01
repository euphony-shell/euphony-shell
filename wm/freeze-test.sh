#!/bin/bash
programs=${EUPHONY_ROOT:-}/usr/local/lib/euphony
freeze_after=${1:-60}
rescue_after=${2:-220}
source=$programs/versions/${3:-$(basename "$(readlink "$programs/current")")}
[ -x "$source/euphony-shell" ] && [ ! -e "$source/real" ] || {
    echo "The current version cannot be used for this." >&2
    exit 1
}
[ -w "$programs/versions" ] || {
    echo "This needs sudo." >&2
    exit 1
}
id=$(date +%F_%H-%M-%S)-freezes
place=$programs/versions/$id
mkdir -p "$place/real" &&
    cp "$source/euphony-shell" "$place/real/" &&
    cp "$source/euphony-ui" "$place/" || exit 1
cat > "$place/euphony-shell" <<END
#!/bin/bash
here=\$(dirname "\$(realpath "\$0")")
wm=\${XDG_RUNTIME_DIR:-/run/user/\$UID}/euphony-session/wm
(
    sleep $freeze_after
    [ "\$(cat "\$wm")" = \$\$ ] || exit
    kill -STOP \$\$
    sleep $rescue_after
    [ "\$(cat "\$wm")" = \$\$ ] || exit
    "\$here/../../euphony" back
) > /dev/null 2>&1 &
exec "\$here/real/euphony-shell" "\$@"
END
chmod +x "$place/euphony-shell"
echo "$id"
