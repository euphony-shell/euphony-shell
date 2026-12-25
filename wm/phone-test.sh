#!/bin/bash
here=$(dirname "$(realpath "$0")")
place=$(mktemp -d)
port=$((20000 + RANDOM % 20000))
trap 'kill "$server" 2> /dev/null; wait "$server" 2> /dev/null; rm -rf "$place"' EXIT
cp "$here/phone.sh" "$place/"
printf '#!/bin/bash\necho "$*" >> "%s/calls"\necho "asked for $*"\n' "$place" > "$place/euphony"
chmod +x "$place"/{phone.sh,euphony}
for key in host phone watcher stranger; do
    ssh-keygen -q -t ed25519 -N "" -f "$place/$key"
done
(printf 'command="%s/phone.sh",restrict ' "$place"; cat "$place/phone.pub") > "$place/keys"
(printf 'command="%s/phone.sh status",restrict ' "$place"; cat "$place/watcher.pub") >> "$place/keys"
cat > "$place/config" <<END
ListenAddress 127.0.0.1
Port $port
HostKey $place/host
AuthorizedKeysFile $place/keys
PidFile none
StrictModes no
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
Subsystem sftp internal-sftp
END
/usr/sbin/sshd -D -e -f "$place/config" 2> "$place/log" &
server=$!
options=(-F none -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=no
    -o UserKnownHostsFile="$place/hosts" -o ConnectTimeout=5 -o LogLevel=ERROR)

phone() {
    timeout 10 ssh "${options[@]}" -i "$place/${holder:-phone}" -p "$port" 127.0.0.1 "$@" < /dev/null
}

check() {
    if eval "$2"; then
        echo "ok: $1"
    else
        echo "FAILED: $1"
        tail -n 10 "$place/log"
        exit 1
    fi
}

for _ in {1..50}; do
    grep -q listening "$place/log" && break
    sleep 0.1
done
for command in status restart back login; do
    check "$command is passed on" '[ "$(phone '"$command"')" = "asked for '"$command"'" ]'
done
check "nothing else was called" '[ "$(paste -sd " " "$place/calls")" = "status restart back login" ]'
refused=("" id save "use x" "status; id" "status && id" "status
id" " status" 'status $(id)' "bash -i" "fall-back x")
for command in "${refused[@]}"; do
    check "refused: '${command//$'\n'/\\n}'" '! phone "$command" > "$place/said" 2>&1 && grep -q "^Only status" "$place/said"'
done
check "refused commands never ran" '[ "$(wc -l < "$place/calls")" = 4 ]'
check "a key can be limited to status" '[ "$(holder=watcher phone status)" = "asked for status" ]'
for command in restart back login; do
    check "that key cannot $command" '! holder=watcher phone '"$command"' > /dev/null 2>&1'
done
check "refused actions never ran" '[ "$(wc -l < "$place/calls")" = 5 ]'
check "no terminal is given" 'phone -tt status 2>&1 | grep -q "PTY allocation request failed"'
echo secret > "$place/secret"
check "files cannot be copied" \
    '! timeout 10 scp "${options[@]}" -i "$place/phone" -P "$port" "127.0.0.1:$place/secret" "$place/stolen" 2> /dev/null && [ ! -e "$place/stolen" ]'
check "connections cannot be passed through" \
    'timeout 10 ssh "${options[@]}" -i "$place/phone" -p "$port" -W "127.0.0.1:$port" 127.0.0.1 < /dev/null > /dev/null 2>&1; grep -q "refused local port forward" "$place/log"'
check "other keys are refused" \
    '! timeout 10 ssh "${options[@]}" -i "$place/stranger" -p "$port" 127.0.0.1 status > /dev/null 2>&1'
